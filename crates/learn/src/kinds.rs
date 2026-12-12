//! Changing a kind re-runs the backtest of every behaviour that reads it (Build 14).
//!
//! A behaviour reads a kind when it belongs to that kind, when one of its `reads` names
//! an attribute of that kind (`pack/kind.name`), or when it reacts to an event type that
//! kind declares. Each kind is known by the digest of its definition. The first time a
//! kind is seen, its digest is noted; when it changes, each behaviour that reads it is
//! backtested again, once per new definition, and the result is kept.
//!
//! The backtest is a [`Backtest`]: package 2.3's harness where a pack wires one. With
//! none, [`ByLedger`] re-scores the behaviour's settled record against the global base
//! rate on the side that accepts.

use std::collections::BTreeSet;

use evals::split::Dated;
use kernel::ledger::digest;
use kernel::nouns::{BehaviourId, KindId, Time};
use kernel::schema::Schema;
use scoring::ledger::{GLOBAL_BASE_RATE, Ledger};
use store::rusqlite::{OptionalExtension, params};

use crate::gate::{Verdict, backtest};
use crate::util::found;
use crate::{Learn, Result};

/// A behaviour's backtest, as the schema now stands.
pub trait Backtest {
    /// `None` when there is too little to test on.
    fn run(
        &self,
        schema: &Schema,
        behaviour: &BehaviourId,
        ledger: &Ledger,
        now: Time,
    ) -> Result<Option<Verdict>>;
}

/// The settled record of a behaviour: its forecasts' scores against the global base rate
/// on the same forecasts, on the side that accepts. It passes when it scores strictly
/// better.
pub struct ByLedger;

struct Scored {
    key: String,
    opened: Time,
    known: Time,
    score: f64,
    base: f64,
}

impl Dated for Scored {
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

impl Backtest for ByLedger {
    fn run(
        &self,
        _schema: &Schema,
        behaviour: &BehaviourId,
        ledger: &Ledger,
        now: Time,
    ) -> Result<Option<Verdict>> {
        let items: Vec<Scored> = found(ledger, now)
            .into_iter()
            .filter(|f| {
                f.forecast
                    .frame
                    .setup
                    .behaviours
                    .iter()
                    .any(|b| b.behaviour == *behaviour)
            })
            .filter_map(|f| {
                let s = f.score?;
                Some(Scored {
                    key: f.forecast.id.to_string(),
                    opened: f.forecast.question.opened,
                    known: f.known,
                    score: s.value.as_number()?,
                    base: s.baselines.get(GLOBAL_BASE_RATE)?.as_number()?,
                })
            })
            .collect();
        Ok(backtest(items, |_| Some(()), |_, s| Ok(s.base), |_, s| Ok(s.score))?.map(|(_, v)| v))
    }
}

/// One behaviour backtested again after a kind it reads changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Rerun {
    pub behaviour: BehaviourId,
    pub kind: KindId,
    /// The digest of the kind's new definition.
    pub hash: String,
    /// `None` when there was too little to test on.
    pub verdict: Option<Verdict>,
}

/// The behaviours that read a kind.
pub fn readers(schema: &Schema, kind: &KindId) -> Vec<BehaviourId> {
    let prefix = format!("{kind}.");
    let events: BTreeSet<_> = schema
        .kinds
        .get(kind)
        .map(|k| k.events.keys().cloned().collect())
        .unwrap_or_default();
    schema
        .behaviours
        .values()
        .filter(|b| {
            b.kind == *kind
                || b.reads.iter().any(|r| r.starts_with(&prefix))
                || b.on.iter().any(|e| events.contains(e))
        })
        .map(|b| b.behaviour.clone())
        .collect()
}

impl Learn<'_> {
    /// Look for kinds whose definition changed since they were last seen, and backtest
    /// again every behaviour that reads one.
    pub fn kinds_changed(
        &self,
        schema: &Schema,
        ledger: &Ledger,
        test: &dyn Backtest,
        now: Time,
    ) -> Result<Vec<Rerun>> {
        let mut out = Vec::new();
        for (kind, def) in &schema.kinds {
            let hash = digest(def)[..16].to_owned();
            let seen: Option<String> = self.db.read_sql(|c| {
                c.query_row(
                    "SELECT kind_hash FROM learn_reruns WHERE behaviour = '' AND kind = ?1
                     ORDER BY at DESC, rowid DESC LIMIT 1",
                    [kind.as_str()],
                    |r| r.get(0),
                )
                .optional()
            })?;
            if seen.as_deref() == Some(hash.as_str()) {
                continue;
            }
            // The kind's own row notes the definition seen.
            self.db.write_sql(|tx| {
                tx.execute(
                    "INSERT OR REPLACE INTO learn_reruns (behaviour, kind, kind_hash, passed, why, at)
                     VALUES ('', ?1, ?2, NULL, ?3, ?4)",
                    params![
                        kind.as_str(),
                        hash,
                        if seen.is_some() { "changed" } else { "first seen" },
                        now.0
                    ],
                )
            })?;
            if seen.is_none() {
                continue;
            }
            for behaviour in readers(schema, kind) {
                let verdict = test.run(schema, &behaviour, ledger, now)?;
                let why = match &verdict {
                    None => "too little to test on".to_owned(),
                    Some(v) => format!(
                        "{:.3} against {:.3} on {} settled",
                        v.candidate, v.current, v.accepted_on
                    ),
                };
                self.db.write_sql(|tx| {
                    tx.execute(
                        "INSERT OR REPLACE INTO learn_reruns
                         (behaviour, kind, kind_hash, passed, why, at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![
                            behaviour.as_str(),
                            kind.as_str(),
                            hash,
                            verdict.as_ref().map(|v| v.kept),
                            why,
                            now.0
                        ],
                    )
                })?;
                out.push(Rerun {
                    behaviour,
                    kind: kind.clone(),
                    hash: hash.clone(),
                    verdict,
                });
            }
        }
        Ok(out)
    }

    /// The backtests re-run for a behaviour, oldest first: the kind, its digest, and
    /// whether it passed (`None` when there was too little to test on).
    pub fn reruns(&self, behaviour: &BehaviourId) -> Result<Vec<(KindId, String, Option<bool>)>> {
        Ok(self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT kind, kind_hash, passed FROM learn_reruns WHERE behaviour = ?1
                 ORDER BY at, rowid",
            )?;
            q.query_map([behaviour.as_str()], |r| {
                Ok((KindId::new(r.get::<_, String>(0)?), r.get(1)?, r.get(2)?))
            })?
            .collect()
        })?)
    }
}
