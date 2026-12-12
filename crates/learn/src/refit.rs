//! Weekly refits (Builds 1, 9; design §07 "Fitted models"): each fitted base rate is refit
//! for each entity from every outcome settled so far. An entity with few outcomes starts
//! from a prior pooled across the entities of its kind: its rate is
//! `(yes + w × pooled) ÷ (n + w)`, with `w` the prior's weight in outcomes, so it begins at
//! the kind's rate and moves to its own as its outcomes add up. A behaviour belongs to one
//! kind, so the entities its forecasts are about are the entities of that kind.
//!
//! A refit is kept only if it passes the backtest gate: fitted on the oldest 60% of the
//! template's settled questions, it must score strictly better on the next 20% than the
//! fit in force, or, where nothing was fitted before, than the kind's base rate. A refit
//! does not restart the track record (§08 "What restarts a record"). The fits are kept as
//! versions per behaviour, template and entity; the pooled prior is kept beside them, for
//! an entity with none of its own yet.

use std::collections::{BTreeMap, BTreeSet};

use evals::split::Dated;
use kernel::ledger::Forecast;
use kernel::nouns::{BehaviourId, EntityId, QuestionTemplateId, Time};
use kernel::schema::Grounding;
use scoring::ledger::{Ledger, is_live};
use store::rusqlite::params;

use crate::gate::{Verdict, backtest};
use crate::util::{brier01, first_of_two, found};
use crate::{Learn, Result};

/// The form whose rate is refit.
pub const BASE_RATE: &str = "base_rate";

/// The entity column of the pooled prior's row.
const POOLED: &str = "*";

/// One fit in force.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub behaviour: BehaviourId,
    pub template: QuestionTemplateId,
    /// `None` for the prior pooled across the kind.
    pub entity: Option<EntityId>,
    pub version: u32,
    pub rate: f64,
    /// The entity's own outcomes it was fitted on.
    pub n: usize,
    /// The pooled rate it started from.
    pub pooled: f64,
    pub at: Time,
}

/// One refit: the behaviour and template, and what the gate found, if it could run.
#[derive(Clone, Debug, PartialEq)]
pub struct Refitted {
    pub behaviour: BehaviourId,
    pub template: QuestionTemplateId,
    pub verdict: Option<Verdict>,
}

/// One settled yes-or-no question: whether its first outcome happened.
#[derive(Clone, Debug)]
pub(crate) struct Outcome01 {
    key: String,
    pub subject: EntityId,
    pub opened: Time,
    pub known: Time,
    pub yes: bool,
}

impl Dated for Outcome01 {
    fn key(&self) -> &str {
        &self.key
    }
    fn at(&self) -> Time {
        self.opened
    }
    fn known_at(&self) -> Time {
        self.known
    }
}

/// The settled live questions of a yes-or-no `template` by `now`, each once, among
/// forecasts `keep` accepts.
pub(crate) fn outcomes(
    ledger: &Ledger,
    template: &QuestionTemplateId,
    now: Time,
    keep: impl Fn(&Forecast) -> bool,
) -> Vec<Outcome01> {
    let mut once: BTreeMap<(EntityId, Time), Outcome01> = BTreeMap::new();
    for f in found(ledger, now) {
        let q = &f.forecast.question;
        if q.template != *template || !is_live(f.forecast) || !keep(f.forecast) {
            continue;
        }
        let Some(first) = first_of_two(&q.answer) else {
            continue;
        };
        once.entry((q.subject.clone(), q.opened))
            .or_insert_with(|| Outcome01 {
                key: format!("{}@{}", q.subject, q.opened.0),
                subject: q.subject.clone(),
                opened: q.opened,
                known: f.known,
                yes: f.value.as_text() == Some(first),
            });
    }
    once.into_values().collect()
}

/// A rate for each entity from its own outcomes and the prior pooled across all of them.
/// The pooled rate counts each outcome once more than it happened, so it is never 0 or 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Pooled {
    pub pooled: f64,
    /// Each entity's rate and its number of outcomes.
    pub rates: BTreeMap<EntityId, (f64, usize)>,
}

impl Pooled {
    pub(crate) fn fit<'o>(
        outcomes: impl IntoIterator<Item = &'o Outcome01>,
        weight: f64,
    ) -> Pooled {
        let mut counts: BTreeMap<EntityId, (usize, usize)> = BTreeMap::new();
        for o in outcomes {
            let c = counts.entry(o.subject.clone()).or_default();
            c.0 += usize::from(o.yes);
            c.1 += 1;
        }
        let (yes, n) = counts
            .values()
            .fold((0, 0), |(y, n), (cy, cn)| (y + cy, n + cn));
        let pooled = (yes as f64 + 1.0) / (n as f64 + 2.0);
        let rates = counts
            .into_iter()
            .map(|(e, (y, n))| {
                let rate = (y as f64 + weight * pooled) / (n as f64 + weight);
                (e, (rate, n))
            })
            .collect();
        Pooled { pooled, rates }
    }

    /// The rate for an entity: its own, or the pooled prior when it has no outcomes.
    pub fn rate(&self, entity: &EntityId) -> f64 {
        self.rates.get(entity).map_or(self.pooled, |(r, _)| *r)
    }
}

impl Learn<'_> {
    /// Refit every fitted base rate the ledger has forecasts under, each behind the gate.
    pub fn refit(&self, ledger: &Ledger, now: Time) -> Result<Vec<Refitted>> {
        let mut pairs: BTreeSet<(BehaviourId, QuestionTemplateId)> = BTreeSet::new();
        for f in ledger.forecasts().iter().filter(|f| is_live(f)) {
            if first_of_two(&f.question.answer).is_none() {
                continue;
            }
            for b in &f.frame.setup.behaviours {
                if b.class == Grounding::Fitted && b.form == BASE_RATE {
                    pairs.insert((b.behaviour.clone(), f.question.template.clone()));
                }
            }
        }
        let mut done = Vec::new();
        for (behaviour, template) in pairs {
            let verdict = self.refit_one(ledger, &behaviour, &template, now)?;
            done.push(Refitted {
                behaviour,
                template,
                verdict,
            });
        }
        Ok(done)
    }

    fn refit_one(
        &self,
        ledger: &Ledger,
        behaviour: &BehaviourId,
        template: &QuestionTemplateId,
        now: Time,
    ) -> Result<Option<Verdict>> {
        let holds = |f: &Forecast| {
            f.frame
                .setup
                .behaviours
                .iter()
                .any(|b| b.behaviour == *behaviour)
        };
        let items = outcomes(ledger, template, now, holds);
        let in_force = self.fits_in_force(behaviour, template, now)?;
        let pooled_in_force = in_force.get(&None).map(|f| f.rate);
        let weight = self.rules.prior_weight;
        let gated = backtest(
            items,
            |tune| Some(Pooled::fit(tune.iter().copied(), weight)),
            |candidate, o| {
                // What is in force: the entity's fit, else the kind's prior, else (nothing
                // fitted yet) the kind's base rate on the side that tunes.
                let rate = in_force
                    .get(&Some(o.subject.clone()))
                    .map(|f| f.rate)
                    .or(pooled_in_force)
                    .unwrap_or(candidate.pooled);
                Ok(brier01(rate, o.yes))
            },
            |candidate, o| Ok(brier01(candidate.rate(&o.subject), o.yes)),
        )?;
        let Some((fitted, verdict)) = gated else {
            return Ok(None);
        };
        self.record_gate(&format!("refit:{behaviour}:{template}"), &verdict, now)?;
        if verdict.kept {
            self.db.write_sql(|tx| {
                let mut rows: Vec<(String, f64, usize)> = fitted
                    .rates
                    .iter()
                    .map(|(e, (r, n))| (e.to_string(), *r, *n))
                    .collect();
                rows.push((POOLED.to_owned(), fitted.pooled, 0));
                for (entity, rate, n) in rows {
                    let last: Option<u32> = tx.query_row(
                        "SELECT max(version) FROM learn_fits
                         WHERE behaviour = ?1 AND template = ?2 AND entity = ?3",
                        params![behaviour.as_str(), template.as_str(), entity],
                        |r| r.get(0),
                    )?;
                    tx.execute(
                        "INSERT INTO learn_fits (behaviour, template, entity, version, rate, n, pooled, at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![
                            behaviour.as_str(),
                            template.as_str(),
                            entity,
                            last.unwrap_or(0) + 1,
                            rate,
                            n as i64,
                            fitted.pooled,
                            now.0
                        ],
                    )?;
                }
                Ok(())
            })?;
        }
        Ok(Some(verdict))
    }

    /// The fits in force at `at` for a behaviour and template, by entity; `None` keys the
    /// pooled prior.
    fn fits_in_force(
        &self,
        behaviour: &BehaviourId,
        template: &QuestionTemplateId,
        at: Time,
    ) -> Result<BTreeMap<Option<EntityId>, Fit>> {
        let rows: Vec<(String, u32, f64, i64, f64, i64)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT entity, version, rate, n, pooled, at FROM learn_fits
                 WHERE behaviour = ?1 AND template = ?2 AND at <= ?3 ORDER BY entity, version",
            )?;
            q.query_map(params![behaviour.as_str(), template.as_str(), at.0], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })?
            .collect()
        })?;
        Ok(rows
            .into_iter()
            .map(|(entity, version, rate, n, pooled, at)| {
                let entity = (entity != POOLED).then(|| EntityId::new(entity));
                let fit = Fit {
                    behaviour: behaviour.clone(),
                    template: template.clone(),
                    entity: entity.clone(),
                    version,
                    rate,
                    n: n as usize,
                    pooled,
                    at: Time(at),
                };
                (entity, fit)
            })
            .collect())
    }

    /// The fit in force at `at` for an entity: its own, or the pooled prior of its kind
    /// when it has none yet. `None` before any refit was kept.
    pub fn fit_in_force(
        &self,
        behaviour: &BehaviourId,
        template: &QuestionTemplateId,
        entity: &EntityId,
        at: Time,
    ) -> Result<Option<Fit>> {
        let mut fits = self.fits_in_force(behaviour, template, at)?;
        Ok(fits
            .remove(&Some(entity.clone()))
            .or_else(|| fits.remove(&None)))
    }
}
