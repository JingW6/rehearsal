//! The backtest gate (Builds 1, 7, 12; §08 "What restarts a record", "Prompt and schema
//! changes"): a weekly refit, a calibration refit, a prompt change and your own history
//! against reference data are each tuned on the oldest 60% of settled forecasts and kept
//! only if the next 20% strictly improves on what is in force. The newest 20% is never
//! read here. The cut is package 2.3's [`Split`]; an item known only after its cut is not
//! learnt from.

use evals::split::{Dated, Split};
use kernel::nouns::Time;
use serde::{Deserialize, Serialize};
use store::rusqlite::params;

use crate::util::mean;
use crate::{Learn, Result};

/// What the gate found: the mean score, lower is better, of what is in force and of the
/// candidate, on the same items of the side that accepts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub kept: bool,
    pub current: f64,
    pub candidate: f64,
    pub tuned_on: usize,
    pub accepted_on: usize,
}

/// Cut `items` by date, fit a candidate on the side that tunes, and score it beside what
/// is in force on the side that accepts. What is in force is scored with the candidate in
/// hand, for a rule that falls back on what the side that tunes shows (a base rate where
/// nothing was fitted before). `None` when there are too few items to cut, or nothing to
/// fit.
pub fn backtest<T: Dated, C>(
    items: Vec<T>,
    fit: impl FnOnce(&[&T]) -> Option<C>,
    current: impl Fn(&C, &T) -> Result<f64>,
    candidate: impl Fn(&C, &T) -> Result<f64>,
) -> Result<Option<(C, Verdict)>> {
    let Ok(split) = Split::new(items) else {
        return Ok(None);
    };
    let tune = split.tune();
    let Some(c) = fit(&tune) else {
        return Ok(None);
    };
    let (mut now, mut new) = (Vec::new(), Vec::new());
    for item in split.accept() {
        now.push(current(&c, item)?);
        new.push(candidate(&c, item)?);
    }
    let (current, candidate) = (mean(&now), mean(&new));
    let verdict = Verdict {
        kept: !new.is_empty() && candidate < current - 1e-12,
        current,
        candidate,
        tuned_on: tune.len(),
        accepted_on: new.len(),
    };
    Ok(Some((c, verdict)))
}

impl Learn<'_> {
    /// Keep a gate's verdict, kept or not, so a screen can say why a refit was not used.
    pub(crate) fn record_gate(&self, what: &str, v: &Verdict, now: Time) -> Result<()> {
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO learn_gates (what, kept, current, candidate, tuned_on, accepted_on, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    what,
                    v.kept,
                    v.current,
                    v.candidate,
                    v.tuned_on as i64,
                    v.accepted_on as i64,
                    now.0
                ],
            )
        })?;
        Ok(())
    }

    /// The verdicts recorded for `what`, oldest first.
    pub fn gates(&self, what: &str) -> Result<Vec<(Time, Verdict)>> {
        Ok(self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT at, kept, current, candidate, tuned_on, accepted_on FROM learn_gates
                 WHERE what = ?1 ORDER BY at, rowid",
            )?;
            q.query_map([what], |r| {
                Ok((
                    Time(r.get(0)?),
                    Verdict {
                        kept: r.get(1)?,
                        current: r.get(2)?,
                        candidate: r.get(3)?,
                        tuned_on: r.get::<_, i64>(4)? as usize,
                        accepted_on: r.get::<_, i64>(5)? as usize,
                    },
                ))
            })?
            .collect()
        })?)
    }
}
