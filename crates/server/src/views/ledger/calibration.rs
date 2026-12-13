//! Keep a forecast in its original month even after a late outcome or correction.
//! The page cursor and the rolling score tiles never cut this comparison short.
use std::collections::BTreeMap;

use kernel::ledger::{Forecast, Score};
use serde::Serialize;

use super::{Bin, bins, format};

// Bound the extra work and response even for years of changing packs.
const SETUPS: usize = 3;
const MONTHS: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Track {
    pub setup: String,
    pub question: String,
    pub count: usize,
    pub months: Vec<Month>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Month {
    pub month: String,
    pub count: usize,
    pub error: f64,
    pub brier: f64,
    pub bins: Vec<Bin>,
}

#[derive(Default)]
struct Sample {
    p: Vec<f64>,
    outcomes: Vec<bool>,
    loss: f64,
}

impl Sample {
    fn finish(self, month: String) -> Month {
        let count = self.p.len();
        Month {
            month,
            count,
            // Use unrounded commitments, exactly as in the calibration tile.
            error: stats::calibrate::calibration_error(&self.p, &self.outcomes, 10)
                .expect("a non-empty sample of scored binary forecasts"),
            brier: self.loss / count as f64,
            bins: bins(self.p.into_iter().zip(self.outcomes), format::percent),
        }
    }
}

struct Group {
    setup: String,
    question: String,
    count: usize,
    months: BTreeMap<String, Sample>,
}

/// Called in reverse commit order. One entry per current scored forecast, never
/// its superseded resolution. A new model or template gets a separate series.
#[derive(Default)]
pub(super) struct Recent(Vec<Group>);

impl Recent {
    pub fn add(&mut self, f: &Forecast, score: &Score, p: f64, yes: bool) {
        let Some(loss) = score.value.as_number() else {
            return;
        };
        if !(0.0..=1.0).contains(&p) {
            return;
        }
        let setup = &score.setup;
        let group = match self.0.iter_mut().find(|g| g.setup == *setup) {
            Some(group) => group,
            None => {
                if self.0.len() >= SETUPS {
                    return;
                }
                self.0.push(Group {
                    setup: setup.clone(),
                    question: f.question.template.to_string(),
                    count: 0,
                    months: BTreeMap::new(),
                });
                self.0.last_mut().unwrap()
            }
        };
        group.count += 1;
        let month = f.committed_at.to_string()[..7].to_string();
        if group.months.len() >= MONTHS && !group.months.contains_key(&month) {
            return;
        }
        let sample = group.months.entry(month).or_default();
        sample.p.push(p);
        sample.outcomes.push(yes);
        sample.loss += loss;
    }

    pub fn finish(self) -> Vec<Track> {
        self.0
            .into_iter()
            .map(|group| Track {
                setup: group.setup,
                question: group.question,
                count: group.count,
                months: group
                    .months
                    .into_iter()
                    .map(|(m, sample)| sample.finish(m))
                    .collect(),
            })
            .collect()
    }
}
