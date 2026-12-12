//! Assumed values (Build 8; §08 "An assumed value", §04 "From assumed to scored"): a
//! figure you stated for an entity changes only when you change it, or when you accept a
//! proposal. Nothing else here, not a refit, a promotion or a score, writes one.
//!
//! The app proposes after 3 misses in a row: the last three forecasts under the assumed
//! behaviour about the entity, settled since its value last changed and since the last
//! proposal, each missed. A
//! forecast missed when what happened was given less than half (named outcomes), or fell
//! outside its range from the 10th to the 90th percentile (a number). For a number the
//! proposal suggests a range that takes in what happened, around its median; you accept
//! it, decline it, or state your own.

use std::collections::BTreeSet;

use kernel::nouns::{BehaviourId, EntityId, ForecastId, Time, Value};
use kernel::questions::Distribution;
use kernel::schema::{AssumedRange, Grounding, Schema};
use scoring::ledger::Ledger;
use serde::{Deserialize, Serialize};
use store::rusqlite::{OptionalExtension, params};

use crate::util::{found, from_json, to_json};
use crate::{Learn, LearnError, Result};

/// Who set the value in force.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    /// The pack's own range, as shipped.
    Pack,
    You,
    /// A proposal you accepted.
    Proposal,
}

/// The assumed value in force for a behaviour and an entity.
#[derive(Clone, Debug, PartialEq)]
pub struct Assumed {
    pub behaviour: BehaviourId,
    pub entity: EntityId,
    /// 0 for the pack's own range.
    pub version: u32,
    pub range: AssumedRange,
    pub by: By,
    /// When it was set; `None` for the pack's.
    pub at: Option<Time>,
}

/// A forecast under the assumed value that missed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Miss {
    pub forecast: ForecastId,
    pub found: Value,
    pub at: Time,
}

/// A proposal to change an assumed value, after misses in a row.
#[derive(Clone, Debug, PartialEq)]
pub struct AssumedProposal {
    pub id: String,
    pub behaviour: BehaviourId,
    pub entity: EntityId,
    pub misses: Vec<Miss>,
    /// For a number, a range that takes in what happened. None for named outcomes: you
    /// state the new value yourself.
    pub suggested: Option<AssumedRange>,
    /// Proposed, accepted or declined.
    pub state: String,
    pub at: Time,
}

/// Whether what was found missed the forecast. `None` when the value does not fit it.
fn missed(d: &Distribution, v: &Value) -> Option<bool> {
    match (d, v) {
        (Distribution::Outcomes(p), Value::Text(o)) => Some(p.get(o).copied().unwrap_or(0.0) < 0.5),
        (Distribution::Quantiles { points, .. }, Value::Number(y)) => {
            let low = points.iter().min_by(|a, b| a.level.total_cmp(&b.level))?;
            let high = points.iter().max_by(|a, b| a.level.total_cmp(&b.level))?;
            Some(*y < low.value || *y > high.value)
        }
        _ => None,
    }
}

fn check_range(r: &AssumedRange) -> Result<()> {
    if !(r.low <= r.best && r.best <= r.high) || !(r.sure > 0.0 && r.sure <= 1.0) {
        return Err(LearnError::Invalid(
            "a stated range needs low <= best <= high, and a sureness above 0 and at most 1".into(),
        ));
    }
    Ok(())
}

fn by_name(text: &str) -> By {
    if text == "proposal" {
        By::Proposal
    } else {
        By::You
    }
}

type ProposalRow = (String, String, String, String, Option<String>, String, i64);

impl Learn<'_> {
    /// The assumed value in force at `at`: the last you set or accepted by then, or the
    /// pack's own range.
    pub fn assumed(
        &self,
        schema: &Schema,
        behaviour: &BehaviourId,
        entity: &EntityId,
        at: Time,
    ) -> Result<Option<Assumed>> {
        let row: Option<(u32, String, String, i64)> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT version, range, by, at FROM learn_assumed
                 WHERE behaviour = ?1 AND entity = ?2 AND at <= ?3
                 ORDER BY version DESC LIMIT 1",
                params![behaviour.as_str(), entity.as_str(), at.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
        })?;
        if let Some((version, range, by, set)) = row {
            return Ok(Some(Assumed {
                behaviour: behaviour.clone(),
                entity: entity.clone(),
                version,
                range: from_json(&range, "an assumed range")?,
                by: by_name(&by),
                at: Some(Time(set)),
            }));
        }
        Ok(schema
            .behaviours
            .get(behaviour)
            .and_then(|b| b.assumed.clone())
            .map(|range| Assumed {
                behaviour: behaviour.clone(),
                entity: entity.clone(),
                version: 0,
                range,
                by: By::Pack,
                at: None,
            }))
    }

    fn put_assumed(
        &self,
        behaviour: &BehaviourId,
        entity: &EntityId,
        range: &AssumedRange,
        by: &str,
        proposal: Option<&str>,
        now: Time,
    ) -> Result<u32> {
        check_range(range)?;
        let json = to_json(range);
        Ok(self.db.write_sql(|tx| {
            let last: Option<u32> = tx.query_row(
                "SELECT max(version) FROM learn_assumed WHERE behaviour = ?1 AND entity = ?2",
                params![behaviour.as_str(), entity.as_str()],
                |r| r.get(0),
            )?;
            let version = last.unwrap_or(0) + 1;
            tx.execute(
                "INSERT INTO learn_assumed (behaviour, entity, version, range, by, proposal, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    behaviour.as_str(),
                    entity.as_str(),
                    version,
                    json,
                    by,
                    proposal,
                    now.0
                ],
            )?;
            Ok(version)
        })?)
    }

    /// You change an assumed value. Returns its new version.
    pub fn set_assumed(
        &self,
        schema: &Schema,
        behaviour: &BehaviourId,
        entity: &EntityId,
        range: &AssumedRange,
        now: Time,
    ) -> Result<u32> {
        match schema.behaviours.get(behaviour) {
            Some(b) if b.grounding == Grounding::Assumed => {}
            Some(_) => {
                return Err(LearnError::Refused(format!(
                    "{behaviour} is not an assumed behaviour"
                )));
            }
            None => return Err(LearnError::Invalid(format!("no behaviour {behaviour}"))),
        }
        self.put_assumed(behaviour, entity, range, "you", None, now)
    }

    /// Look for 3 misses in a row under each assumed behaviour, for each entity, and
    /// propose a change where they are found. Returns the proposals made now.
    pub fn check_misses(
        &self,
        schema: &Schema,
        ledger: &Ledger,
        now: Time,
    ) -> Result<Vec<AssumedProposal>> {
        let assumed: BTreeSet<&BehaviourId> = schema
            .behaviours
            .values()
            .filter(|b| b.grounding == Grounding::Assumed)
            .map(|b| &b.behaviour)
            .collect();
        let settled = found(ledger, now);
        let mut pairs: BTreeSet<(BehaviourId, EntityId)> = BTreeSet::new();
        for f in &settled {
            for b in &f.forecast.frame.setup.behaviours {
                if assumed.contains(&b.behaviour) {
                    pairs.insert((b.behaviour.clone(), f.forecast.question.subject.clone()));
                }
            }
        }
        let mut made = Vec::new();
        for (behaviour, entity) in pairs {
            let Some(value) = self.assumed(schema, &behaviour, &entity, now)? else {
                continue;
            };
            // After a proposal, the misses are counted again from it.
            let last: Option<i64> = self.db.read_sql(|c| {
                c.query_row(
                    "SELECT max(at) FROM learn_assumed_proposals WHERE behaviour = ?1 AND entity = ?2",
                    params![behaviour.as_str(), entity.as_str()],
                    |r| r.get(0),
                )
            })?;
            let since = value
                .at
                .unwrap_or(Time::EARLIEST)
                .max(last.map_or(Time::EARLIEST, Time));
            let mut mine: Vec<(Time, &ForecastId, Option<bool>, &Value)> = settled
                .iter()
                .filter(|f| {
                    f.forecast.question.subject == entity
                        && f.known > since
                        && f.forecast
                            .frame
                            .setup
                            .behaviours
                            .iter()
                            .any(|b| b.behaviour == behaviour)
                })
                .map(|f| {
                    (
                        f.known,
                        &f.forecast.id,
                        missed(&f.forecast.distribution, f.value),
                        f.value,
                    )
                })
                .collect();
            mine.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
            let n = self.rules.misses;
            if mine.len() < n || !mine[mine.len() - n..].iter().all(|m| m.2 == Some(true)) {
                continue;
            }
            let misses: Vec<Miss> = mine[mine.len() - n..]
                .iter()
                .map(|(at, f, _, v)| Miss {
                    forecast: (*f).clone(),
                    found: (*v).clone(),
                    at: *at,
                })
                .collect();
            let suggested = suggest(&value.range, &misses);
            let id = kernel::ledger::digest(&(
                behaviour.as_str(),
                entity.as_str(),
                misses
                    .iter()
                    .map(|m| m.forecast.as_str())
                    .collect::<Vec<_>>(),
            ));
            let added = self.db.write_sql(|tx| {
                tx.execute(
                    "INSERT OR IGNORE INTO learn_assumed_proposals
                     (id, behaviour, entity, misses, suggested, state, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'proposed', ?6)",
                    params![
                        id,
                        behaviour.as_str(),
                        entity.as_str(),
                        to_json(&misses),
                        suggested.as_ref().map(to_json),
                        now.0
                    ],
                )
            })?;
            if added == 1 {
                made.push(AssumedProposal {
                    id,
                    behaviour,
                    entity,
                    misses,
                    suggested,
                    state: "proposed".into(),
                    at: now,
                });
            }
        }
        Ok(made)
    }

    /// The proposals made for a behaviour and an entity, oldest first.
    pub fn assumed_proposals(
        &self,
        behaviour: &BehaviourId,
        entity: &EntityId,
    ) -> Result<Vec<AssumedProposal>> {
        let rows: Vec<ProposalRow> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT id, behaviour, entity, misses, suggested, state, at
                 FROM learn_assumed_proposals WHERE behaviour = ?1 AND entity = ?2
                 ORDER BY at, id",
            )?;
            q.query_map(params![behaviour.as_str(), entity.as_str()], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?
            .collect()
        })?;
        rows.into_iter().map(proposal_of).collect()
    }

    fn assumed_proposal(&self, id: &str) -> Result<AssumedProposal> {
        let row: Option<ProposalRow> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT id, behaviour, entity, misses, suggested, state, at
                 FROM learn_assumed_proposals WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()
        })?;
        row.map(proposal_of)
            .unwrap_or_else(|| Err(LearnError::Invalid(format!("no proposal {id}"))))
    }

    /// You accept a proposal: its suggested range becomes the value in force. Returns
    /// the new version.
    pub fn accept_assumed(&self, id: &str, now: Time) -> Result<u32> {
        let p = self.assumed_proposal(id)?;
        if p.state != "proposed" {
            return Err(LearnError::Refused(format!("proposal {id} is {}", p.state)));
        }
        let Some(range) = &p.suggested else {
            return Err(LearnError::Refused(
                "this proposal suggests no range: state the value yourself".into(),
            ));
        };
        let version =
            self.put_assumed(&p.behaviour, &p.entity, range, "proposal", Some(id), now)?;
        self.decide_assumed(id, "accepted", now)?;
        Ok(version)
    }

    /// You decline a proposal. The value in force is unchanged.
    pub fn decline_assumed(&self, id: &str, now: Time) -> Result<()> {
        let p = self.assumed_proposal(id)?;
        if p.state != "proposed" {
            return Err(LearnError::Refused(format!("proposal {id} is {}", p.state)));
        }
        self.decide_assumed(id, "declined", now)
    }

    fn decide_assumed(&self, id: &str, state: &str, now: Time) -> Result<()> {
        self.db.write_sql(|tx| {
            tx.execute(
                "UPDATE learn_assumed_proposals SET state = ?2, decided_at = ?3 WHERE id = ?1",
                params![id, state, now.0],
            )
        })?;
        Ok(())
    }
}

fn proposal_of(r: ProposalRow) -> Result<AssumedProposal> {
    let (id, behaviour, entity, misses, suggested, state, at) = r;
    Ok(AssumedProposal {
        misses: from_json(&misses, "misses")?,
        suggested: suggested
            .map(|s| from_json(&s, "a suggested range"))
            .transpose()?,
        id,
        behaviour: BehaviourId::new(behaviour),
        entity: EntityId::new(entity),
        state,
        at: Time(at),
    })
}

/// For numbers: a range that takes in the stated one and what happened, around the
/// median of what happened. None when what happened is not a number.
fn suggest(range: &AssumedRange, misses: &[Miss]) -> Option<AssumedRange> {
    let mut xs: Vec<f64> = misses
        .iter()
        .map(|m| m.found.as_number())
        .collect::<Option<_>>()?;
    xs.sort_by(f64::total_cmp);
    let best = kernel::questions::quantile(&xs, 0.5);
    Some(AssumedRange {
        param: range.param.clone(),
        low: range.low.min(xs[0]),
        best,
        high: range.high.max(xs[xs.len() - 1]),
        sure: range.sure,
    })
}
