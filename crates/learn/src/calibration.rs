//! Calibration refits (Build 1; design §07 "Calibration", §08 "Calibration", "What
//! restarts a record"): each week, for each set-up of a yes-or-no template with 50 or more
//! scored forecasts on the side that tunes, a sigmoid map from the probability committed
//! to a recalibrated one is fitted, and kept only if it passes the backtest gate: on the
//! next 20% its Brier score is strictly lower than that of the map in force, or of the
//! committed probabilities themselves where no map was kept before. A kept map is a new
//! version for that set-up; a calibration refit does not restart the track record.

use std::collections::BTreeSet;

use evals::split::Dated;
use kernel::nouns::Time;
use kernel::questions::Distribution;
use scoring::ledger::{Ledger, is_live};
use stats::calibrate::Platt;
use store::rusqlite::params;

use crate::gate::{Verdict, backtest};
use crate::util::{brier01, first_of_two, found};
use crate::{Learn, Result};

/// Scored forecasts on the side that tunes before a map is fitted.
pub const AFTER: usize = scoring::calibrate::AFTER;

/// A kept map.
#[derive(Clone, Debug, PartialEq)]
pub struct Map {
    pub setup: String,
    pub version: u32,
    pub map: Platt,
    pub fitted_on: usize,
    pub at: Time,
}

/// One scored yes-or-no forecast: the probability it committed to its first outcome.
struct Scored {
    key: String,
    opened: Time,
    known: Time,
    p: f64,
    yes: bool,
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

impl Learn<'_> {
    /// Refit the calibration map of every set-up of a yes-or-no template, each behind
    /// the gate.
    pub fn recalibrate(&self, ledger: &Ledger, now: Time) -> Result<Vec<(String, Verdict)>> {
        let setups: BTreeSet<String> = ledger
            .forecasts()
            .iter()
            .filter(|f| is_live(f) && first_of_two(&f.question.answer).is_some())
            .map(|f| f.frame.setup.digest())
            .collect();
        let mut done = Vec::new();
        for setup in setups {
            if let Some(v) = self.recalibrate_one(ledger, &setup, now)? {
                done.push((setup, v));
            }
        }
        Ok(done)
    }

    fn recalibrate_one(&self, ledger: &Ledger, setup: &str, now: Time) -> Result<Option<Verdict>> {
        let items: Vec<Scored> = found(ledger, now)
            .into_iter()
            .filter(|f| is_live(f.forecast) && f.score.is_some())
            .filter(|f| f.forecast.frame.setup.digest() == setup)
            .filter_map(|f| {
                let first = first_of_two(&f.forecast.question.answer)?;
                let Distribution::Outcomes(p) = &f.forecast.distribution else {
                    return None;
                };
                Some(Scored {
                    key: f.forecast.id.to_string(),
                    opened: f.forecast.question.opened,
                    known: f.known,
                    p: *p.get(first)?,
                    yes: f.value.as_text() == Some(first),
                })
            })
            .collect();
        let in_force = self.calibration_in_force(setup, now)?.map(|m| m.map);
        let gated = backtest(
            items,
            |tune| {
                if tune.len() < AFTER {
                    return None;
                }
                let p: Vec<f64> = tune.iter().map(|s| s.p).collect();
                let y: Vec<bool> = tune.iter().map(|s| s.yes).collect();
                Platt::fit(&p, &y).ok().map(|map| (map, tune.len()))
            },
            |_, s| Ok(brier01(in_force.map_or(s.p, |m| m.map(s.p)), s.yes)),
            |(map, _), s| Ok(brier01(map.map(s.p), s.yes)),
        )?;
        let Some(((map, fitted_on), verdict)) = gated else {
            return Ok(None);
        };
        self.record_gate(&format!("calibration:{setup}"), &verdict, now)?;
        if verdict.kept {
            self.db.write_sql(|tx| {
                let last: Option<u32> = tx.query_row(
                    "SELECT max(version) FROM learn_calibrations WHERE setup = ?1",
                    [setup],
                    |r| r.get(0),
                )?;
                tx.execute(
                    "INSERT INTO learn_calibrations (setup, version, a, b, fitted_on, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        setup,
                        last.unwrap_or(0) + 1,
                        map.a,
                        map.b,
                        fitted_on as i64,
                        now.0
                    ],
                )
            })?;
        }
        Ok(Some(verdict))
    }

    /// The map in force at `at` for a set-up: the last one kept by then.
    pub fn calibration_in_force(&self, setup: &str, at: Time) -> Result<Option<Map>> {
        let rows: Vec<(u32, f64, f64, i64, i64)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT version, a, b, fitted_on, at FROM learn_calibrations
                 WHERE setup = ?1 AND at <= ?2 ORDER BY version DESC LIMIT 1",
            )?;
            q.query_map(params![setup, at.0], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect()
        })?;
        Ok(rows
            .into_iter()
            .next()
            .map(|(version, a, b, fitted_on, at)| Map {
                setup: setup.to_owned(),
                version,
                map: Platt { a, b },
                fitted_on: fitted_on as usize,
                at: Time(at),
            }))
    }
}
