//! Scored steps (Builds 4, 6, 14; `[Evidence]`): a settled forecast that cited a belief
//! moves it once per record, by 0.10 × (outcome − stated probability), at most 0.10 either
//! way, through the kernel's `revise`. A record that has moved a belief moves it no more,
//! whatever other question it settles.
//!
//! A surprise is first tested against the situational readings in force when it happened
//! (quarter-end, travel, load: the kind declares them). A reading explains it when the
//! belief has never been surprised the same way outside that reading; then the belief
//! does not move. Otherwise it moves, and the change says which reading was tested.
//!
//! A change of answer reverses the original step with a compensating step whose
//! evidence is the correction. A change of citation alone leaves that step standing.

use std::collections::BTreeMap;

use kernel::api::{Cut, LogId, Revision, Row, Store, revise};
use kernel::ledger::Resolved;
use kernel::nouns::{Belief, BeliefId, BeliefState, EventId, ForecastId, Time, Value};
use kernel::questions::Distribution;
use serde::{Deserialize, Serialize};
use store::rusqlite::{Transaction, params};

use crate::belief::{BeliefOrigin, Held, Kind, StepRow, put_change};
use crate::{Memory, MemoryError, Result};

/// A settled forecast, as it bears on one belief: what the belief expected happened
/// (`observed` 1) or not (0), against the probability the forecast gave it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub forecast: ForecastId,
    /// The ledger row that settled it.
    pub row: String,
    /// The record the forecast was about.
    pub record: EventId,
    pub thread: String,
    /// When the record happened.
    pub at: Time,
    pub observed: f64,
    pub stated: f64,
    /// The situational readings in force then, as the kind declares them.
    pub situation: Vec<String>,
}

/// A forecast's use of a belief: the outcome the belief expects, and the record asked
/// about.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Citation {
    pub belief: BeliefId,
    pub expects: String,
    pub record: EventId,
    pub thread: String,
    pub at: Time,
    pub situation: Vec<String>,
}

/// What one outcome did to a belief.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Moved {
        version: u32,
        delta: f64,
        state: BeliefState,
    },
    /// The record (or this very row) has already been weighed.
    Spent,
    /// A situational reading explained the surprise: no step.
    Explained { reading: String },
    /// The belief is closed.
    Closed,
}

/// What a pass over the ledger did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settled {
    pub stepped: usize,
    pub explained: usize,
    pub reversed: usize,
}

fn put_step(
    tx: &Transaction,
    belief: &BeliefId,
    s: &StepRow,
    now: Time,
) -> store::rusqlite::Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO memory_steps
         (belief, evidence, version, kind, record, thread, at, row, delta, observed, stated,
          reverses, recorded_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            belief.as_str(),
            s.evidence,
            s.version,
            s.kind.as_str(),
            s.record.as_str(),
            s.thread,
            s.at.0,
            s.row,
            s.delta,
            s.observed,
            s.stated,
            s.reverses,
            now.0
        ],
    )?;
    Ok(())
}

fn text_of(value: &Value) -> String {
    match value {
        Value::Text(t) => t.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
    }
}

impl Memory<'_> {
    /// Weigh one settled outcome on a belief.
    pub fn step(&self, belief: &BeliefId, outcome: &Outcome, now: Time) -> Result<Step> {
        let w = self.lock();
        let _g = w.hold();
        self.step_held(belief, outcome, now)
    }

    pub(crate) fn step_held(&self, id: &BeliefId, o: &Outcome, now: Time) -> Result<Step> {
        for (name, p) in [("observed", o.observed), ("stated", o.stated)] {
            if !(p.is_finite() && (0.0..=1.0).contains(&p)) {
                return Err(MemoryError::Invalid(format!(
                    "the {name} value of row {} is a share from 0 to 1",
                    o.row
                )));
            }
        }
        let Some(h) = self.held(id, now)? else {
            return Err(MemoryError::Invalid(format!("no belief {id} is held")));
        };
        if h.current().state == BeliefState::Closed {
            return Ok(Step::Closed);
        }
        let situation = serde_json::to_string(&o.situation).expect("strings serialize");
        let fresh = self.db.write_sql(|tx| {
            tx.execute(
                "INSERT OR IGNORE INTO memory_outcomes
                 (belief, row, forecast, record, thread, at, observed, stated, situation, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    id.as_str(),
                    o.row,
                    o.forecast.as_str(),
                    o.record.as_str(),
                    o.thread,
                    o.at.0,
                    o.observed,
                    o.stated,
                    situation,
                    now.0
                ],
            )
        })? == 1;
        if !fresh {
            return Ok(Step::Spent);
        }
        let result = self.weigh(&h, o, now);
        if result.is_err() {
            // Nothing was weighed: the row may be settled again.
            self.db.write_sql(|tx| {
                tx.execute(
                    "DELETE FROM memory_outcomes WHERE belief = ?1 AND row = ?2",
                    params![id.as_str(), o.row],
                )
            })?;
        }
        result
    }

    fn weigh(&self, h: &Held, o: &Outcome, now: Time) -> Result<Step> {
        let id = h.id().clone();
        let key = if self.wording.step_per_outcome {
            format!("{}#{}", o.record, o.forecast)
        } else {
            o.record.to_string()
        };
        if h.spent(&key) {
            return Ok(Step::Spent);
        }
        let cur = h.current();
        let err = o.observed - o.stated;
        let row = |kind, version, delta| StepRow {
            evidence: key.clone(),
            version,
            kind,
            record: o.record.clone(),
            thread: o.thread.clone(),
            at: o.at,
            row: o.row.clone(),
            delta,
            observed: Some(o.observed),
            stated: Some(o.stated),
            reverses: None,
        };
        let mut tested = Vec::new();
        if err.abs() >= self.rules.surprise - 1e-12 {
            for reading in &o.situation {
                if !self.surprised_outside(&id, reading, err, &o.row)? {
                    let explained = row(Kind::Explained, cur.version, 0.0);
                    self.db.write_sql(|tx| put_step(tx, &id, &explained, now))?;
                    return Ok(Step::Explained {
                        reading: reading.clone(),
                    });
                }
                tested.push(reading.as_str());
            }
        }

        let raw = (self.rules.step * err).clamp(-self.rules.step, self.rules.step);
        let confidence = (cur.confidence + raw).clamp(0.0, 1.0);
        let delta = confidence - cur.confidence;
        let mut standing: Vec<(String, String, Time)> = h
            .standing()
            .iter()
            .map(|s| (s.record.to_string(), s.thread.clone(), s.at))
            .collect();
        standing.push((o.record.to_string(), o.thread.clone(), o.at));
        let (state, closed) = self.next_state(h, confidence, &standing)?;
        let version = cur.version + 1;
        let mut why = format!("record {} settled: {delta:+.2}", o.record);
        for reading in &tested {
            why.push_str(&format!("; {reading} was tested and did not explain it"));
        }
        if let Some(c) = &closed {
            why.push_str(&format!("; closed: {c}"));
        }
        let next = Belief {
            version,
            confidence,
            state,
            evidence: vec![EventId::new(&key)],
            valid_until: closed.is_some().then_some(o.at),
            recorded_at: now,
            rolls_back: None,
            ..cur.clone()
        };
        self.commit(
            &id,
            &row(Kind::Step, version, delta),
            &why,
            closed.as_deref(),
            next,
            now,
        )?;
        Ok(Step::Moved {
            version,
            delta,
            state,
        })
    }

    /// The state after a change: closed under the threshold after enough scored records;
    /// otherwise active once the records make it so (a belief you stated is active).
    fn next_state(
        &self,
        h: &Held,
        confidence: f64,
        standing: &[(String, String, Time)],
    ) -> Result<(BeliefState, Option<String>)> {
        let scored = standing.len();
        if confidence < self.rules.close_under - 1e-9 && scored >= self.rules.close_after {
            return Ok((
                BeliefState::Closed,
                Some(format!(
                    "under {:.2} after {scored} scored records",
                    self.rules.close_under
                )),
            ));
        }
        let state = match h.origin {
            BeliefOrigin::Stated => BeliefState::Active,
            BeliefOrigin::Inferred => {
                let active = if self.wording.count_outcomes {
                    self.activates(&self.outcomes_of(h.id())?)
                } else {
                    self.activates(standing)
                };
                if active {
                    BeliefState::Active
                } else {
                    BeliefState::Candidate
                }
            }
        };
        Ok((state, None))
    }

    /// As first worded: every settled outcome counts, as (row, thread, when).
    fn outcomes_of(&self, id: &BeliefId) -> Result<Vec<(String, String, Time)>> {
        Ok(self.db.read_sql(|c| {
            let mut q =
                c.prepare("SELECT row, thread, at FROM memory_outcomes WHERE belief = ?1")?;
            q.query_map([id.as_str()], |r| {
                Ok((r.get(0)?, r.get(1)?, Time(r.get(2)?)))
            })?
            .collect()
        })?)
    }

    /// Whether the belief was ever surprised the same way outside a reading.
    fn surprised_outside(&self, id: &BeliefId, reading: &str, err: f64, row: &str) -> Result<bool> {
        let rows: Vec<(f64, f64, String)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT observed, stated, situation FROM memory_outcomes
                 WHERE belief = ?1 AND row <> ?2",
            )?;
            q.query_map(params![id.as_str(), row], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect()
        })?;
        Ok(rows.into_iter().any(|(observed, stated, situation)| {
            let e = observed - stated;
            let readings: Vec<String> = serde_json::from_str(&situation).unwrap_or_default();
            e.abs() >= self.rules.surprise - 1e-12
                && e.signum() == err.signum()
                && !readings.iter().any(|r| r == reading)
        }))
    }

    /// Write the step row and the reason, then the version through `revise`. A refused
    /// version leaves the rows uncounted; they are removed.
    fn commit(
        &self,
        id: &BeliefId,
        step: &StepRow,
        why: &str,
        closed: Option<&str>,
        next: Belief,
        now: Time,
    ) -> Result<()> {
        let version = next.version;
        self.db.write_sql(|tx| {
            put_step(tx, id, step, now)?;
            put_change(tx, id, version, why, closed, now)
        })?;
        let undo = || {
            self.db.write_sql(|tx| {
                tx.execute(
                    "DELETE FROM memory_steps WHERE belief = ?1 AND evidence = ?2",
                    params![id.as_str(), step.evidence],
                )?;
                tx.execute(
                    "DELETE FROM memory_changes WHERE belief = ?1 AND version = ?2",
                    params![id.as_str(), version],
                )
            })
        };
        // The card-edit gate is package 3.2's; a step on a belief passes.
        match revise(self.db, now, &[Revision::Step(next)], &|_| true) {
            Ok(done) => match done.refused.into_iter().next() {
                None => Ok(()),
                Some((_, why)) => {
                    undo()?;
                    Err(MemoryError::Refused(why))
                }
            },
            Err(e) => {
                undo()?;
                Err(e.into())
            }
        }
    }

    /// Reverse the steps a ledger row caused, for a correction that replaces it.
    fn reverse_row(&self, replaces: &str, correction: &str, now: Time) -> Result<usize> {
        let beliefs: Vec<String> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT DISTINCT belief FROM memory_steps WHERE row = ?1 AND kind = 'step'",
            )?;
            q.query_map([replaces], |r| r.get(0))?.collect()
        })?;
        let mut reversed = 0;
        for b in beliefs {
            let Some(h) = self.held(&BeliefId::new(b), now)? else {
                continue;
            };
            if h.current().state == BeliefState::Closed {
                continue;
            }
            let key = format!("correction/{correction}");
            if h.spent(&key) {
                continue;
            }
            let Some(step) = h
                .standing()
                .into_iter()
                .find(|s| s.row == replaces)
                .cloned()
            else {
                continue;
            };
            let cur = h.current();
            let confidence = (cur.confidence - step.delta).clamp(0.0, 1.0);
            let delta = confidence - cur.confidence;
            let standing: Vec<(String, String, Time)> = h
                .standing()
                .iter()
                .filter(|s| s.evidence != step.evidence)
                .map(|s| (s.record.to_string(), s.thread.clone(), s.at))
                .collect();
            let (state, closed) = self.next_state(&h, confidence, &standing)?;
            let version = cur.version + 1;
            let mut why = format!(
                "a correction replaced the row that settled record {}: its step of {:+.2} is reversed",
                step.record, step.delta
            );
            if let Some(c) = &closed {
                why.push_str(&format!("; closed: {c}"));
            }
            let row = StepRow {
                evidence: key.clone(),
                version,
                kind: Kind::Compensate,
                row: correction.to_owned(),
                delta,
                observed: None,
                stated: None,
                reverses: Some(step.evidence.clone()),
                ..step.clone()
            };
            let next = Belief {
                version,
                confidence,
                state,
                evidence: vec![EventId::new(&key)],
                valid_until: closed.is_some().then_some(now),
                recorded_at: now,
                rolls_back: None,
                ..cur.clone()
            };
            self.commit(h.id(), &row, &why, closed.as_deref(), next, now)?;
            reversed += 1;
        }
        Ok(reversed)
    }

    /// A forecast cites a belief: when it settles, the belief takes its step.
    pub fn cite(&self, forecast: &ForecastId, c: &Citation, now: Time) -> Result<()> {
        let w = self.lock();
        let _g = w.hold();
        if self.held(&c.belief, now)?.is_none() {
            return Err(MemoryError::Invalid(format!(
                "no belief {} is held",
                c.belief
            )));
        }
        let situation = serde_json::to_string(&c.situation).expect("strings serialize");
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT OR IGNORE INTO memory_citations
                 (forecast, belief, expects, record, thread, at, situation, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    forecast.as_str(),
                    c.belief.as_str(),
                    c.expects,
                    c.record.as_str(),
                    c.thread,
                    c.at.0,
                    situation,
                    now.0
                ],
            )
        })?;
        Ok(())
    }

    /// Walk the ledger as stored by `now`: each resolution of a cited forecast steps the
    /// beliefs it cites, and a change of answer reverses the steps it caused.
    /// Settling again changes nothing.
    pub fn settle(&self, now: Time) -> Result<Settled> {
        let w = self.lock();
        let _g = w.hold();
        let mut cited: BTreeMap<String, Vec<Citation>> = BTreeMap::new();
        let rows: Vec<(String, Citation)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT forecast, belief, expects, record, thread, at, situation
                 FROM memory_citations WHERE recorded_at <= ?1 ORDER BY recorded_at, forecast, belief",
            )?;
            q.query_map([now.0], |r| {
                let situation: String = r.get(6)?;
                Ok((
                    r.get(0)?,
                    Citation {
                        belief: BeliefId::new(r.get::<_, String>(1)?),
                        expects: r.get(2)?,
                        record: EventId::new(r.get::<_, String>(3)?),
                        thread: r.get(4)?,
                        at: Time(r.get(5)?),
                        situation: serde_json::from_str(&situation).unwrap_or_default(),
                    },
                ))
            })?
            .collect()
        })?;
        for (forecast, c) in rows {
            cited.entry(forecast).or_default().push(c);
        }
        let mut done = Settled::default();
        if cited.is_empty() {
            return Ok(done);
        }
        let ledger = self.db.read(LogId::Ledger, &Cut { recorded_at: now })?.rows;
        let mut forecasts = BTreeMap::new();
        // Follow evidence-only revisions back to the resolution that moved confidence.
        let mut originals = BTreeMap::new();
        for row in &ledger {
            match row {
                Row::Forecast(f) => {
                    forecasts.insert(f.id.clone(), f);
                }
                Row::Resolution(r) => {
                    originals.insert(&r.id, r);
                    let (Some(cs), Some(f), Resolved::Value(found)) = (
                        cited.get(r.forecast.as_str()),
                        forecasts.get(&r.forecast),
                        &r.found,
                    ) else {
                        continue;
                    };
                    let Distribution::Outcomes(p) = &f.distribution else {
                        continue;
                    };
                    let found = text_of(found);
                    for c in cs {
                        let o = Outcome {
                            forecast: r.forecast.clone(),
                            row: r.id.clone(),
                            record: c.record.clone(),
                            thread: c.thread.clone(),
                            at: c.at,
                            observed: if found == c.expects { 1.0 } else { 0.0 },
                            stated: p.get(&c.expects).copied().unwrap_or(0.0),
                            situation: c.situation.clone(),
                        };
                        match self.step_held(&c.belief, &o, now)? {
                            Step::Moved { .. } => done.stepped += 1,
                            Step::Explained { .. } => done.explained += 1,
                            Step::Spent | Step::Closed => {}
                        }
                    }
                }
                Row::Correction(c) => {
                    if let Some(original) = originals.remove(&c.replaces) {
                        if c.found == original.found {
                            originals.insert(&c.id, original);
                        } else {
                            done.reversed += self.reverse_row(&original.id, &c.id, now)?;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(done)
    }
}
