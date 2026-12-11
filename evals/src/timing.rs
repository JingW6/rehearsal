//! The timing layer of the fidelity test (§15 "The test the app runs first"): reply or
//! silence, and the delay bucket of a reply, from the hour, the weekday, the person's
//! load and their history, fitted on the first 80% of one person's history.
//!
//! Each is a logistic fit (`stats`): one for a reply, and one for each delay bucket
//! against the others, scaled to sum to one. A fit whose outcome never varies on the
//! training side falls back to its share there, counting each outcome once more than it
//! happened.

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use stats::logistic::{self, Logistic};

/// The ridge penalty on the fits' coefficients, so that a feature that splits the
/// training side cleanly does not run off to infinity.
pub const PENALTY: f64 = 1.0;

/// What the timing layer reads about one message you sent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Features {
    /// The hour of day, 0 to 23, and the weekday, 0 (Monday) to 6, where the person is.
    pub hour: u8,
    pub weekday: u8,
    /// Messages the person had to deal with when it came.
    pub load: f64,
    /// Their share of replies to you before it, counting a reply and a silence once more
    /// than happened.
    pub history: f64,
}

impl Features {
    fn row(&self) -> Vec<f64> {
        let angle = TAU * f64::from(self.hour) / 24.0;
        vec![
            angle.sin(),
            angle.cos(),
            f64::from(u8::from(self.weekday >= 5)),
            self.load.max(0.0).ln_1p(),
            self.history,
        ]
    }
}

/// One yes-or-no fit, or the share of yeses where the outcome never varied.
#[derive(Clone, Debug, PartialEq)]
enum Fit {
    Logistic(Logistic),
    Share(f64),
}

impl Fit {
    fn new(rows: &[Vec<f64>], yes: &[bool]) -> Fit {
        let hits = yes.iter().filter(|y| **y).count();
        if hits > 0
            && hits < yes.len()
            && let Ok(fit) = logistic::fit(rows, yes, PENALTY)
        {
            return Fit::Logistic(fit);
        }
        Fit::Share((hits as f64 + 1.0) / (yes.len() as f64 + 2.0))
    }

    fn probability(&self, row: &[f64]) -> f64 {
        match self {
            Fit::Logistic(l) => l.probability(row),
            Fit::Share(p) => *p,
        }
    }
}

/// The timing layer of one person.
#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    reply: Fit,
    delay: Vec<(String, Fit)>,
}

impl Timing {
    /// Fit on the training side: each message's features, and whether it was answered
    /// and in which delay bucket.
    pub fn fit(seen: &[(Features, Option<&str>)], buckets: &[String]) -> Timing {
        let rows: Vec<Vec<f64>> = seen.iter().map(|(f, _)| f.row()).collect();
        let replied: Vec<bool> = seen.iter().map(|(_, d)| d.is_some()).collect();
        let (reply_rows, delays): (Vec<Vec<f64>>, Vec<&str>) = seen
            .iter()
            .filter_map(|(f, d)| Some((f.row(), (*d)?)))
            .unzip();
        let delay = buckets
            .iter()
            .map(|b| {
                let yes: Vec<bool> = delays.iter().map(|d| *d == b).collect();
                (b.clone(), Fit::new(&reply_rows, &yes))
            })
            .collect();
        Timing {
            reply: Fit::new(&rows, &replied),
            delay,
        }
    }

    /// The chance of a reply.
    pub fn reply(&self, f: &Features) -> f64 {
        self.reply.probability(&f.row())
    }

    /// The chance of each delay bucket, given a reply.
    pub fn delay(&self, f: &Features) -> BTreeMap<String, f64> {
        let row = f.row();
        let raw: Vec<(String, f64)> = self
            .delay
            .iter()
            .map(|(b, fit)| (b.clone(), fit.probability(&row)))
            .collect();
        let total: f64 = raw.iter().map(|(_, p)| p).sum();
        raw.into_iter().map(|(b, p)| (b, p / total)).collect()
    }
}
