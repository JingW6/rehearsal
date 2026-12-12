//! Scores (§03 "Answer shape", §08 "Ranking metric"). Each answer shape has one rule it
//! is ranked on: the Brier score for named outcomes, pinball loss over the quantiles for
//! a number. Those two are the kernel's, so the ledger and this crate cannot disagree.
//! The log score and the interval score are computed and reported beside them, and
//! nothing here ranks on them. Every score is lower-is-better.
//!
//! The Brier score is half the squared error summed over the named outcomes, 0 to 1. For
//! a yes or no question it is (p − y)²: 80% on what happened scores 0.04.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use kernel::decimal::Decimal;
use kernel::ledger::{self, Loss, Rule};
use kernel::nouns::Value;
use kernel::questions::{Distribution, Quantile};

pub use kernel::ledger::{brier, pinball};

/// The log score: minus the natural log of the probability given to what happened.
/// Infinite when that outcome was given nothing.
pub fn log_score(p: &BTreeMap<String, f64>, outcome: &str) -> f64 {
    -p.get(outcome).copied().unwrap_or(0.0).ln()
}

/// The interval score of a central interval meant to hold `1 - alpha` of the mass
/// (Gneiting and Raftery 2007): its width, plus `2 / alpha` times how far the value fell
/// outside it.
pub fn interval_score(low: f64, high: f64, alpha: f64, y: f64) -> f64 {
    (high - low) + 2.0 / alpha * ((low - y).max(0.0) + (y - high).max(0.0))
}

/// The interval score of one central interval, with the share it was meant to hold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IntervalScore {
    pub coverage: f64,
    pub value: f64,
}

/// An interval score for each pair of quantiles symmetric about the median: levels `q`
/// and `1 - q` make an interval meant to hold `1 - 2q`. Widest first.
pub fn interval_scores(points: &[Quantile], y: f64) -> Vec<IntervalScore> {
    points
        .iter()
        .filter(|lo| lo.level < 0.5)
        .filter_map(|lo| {
            let hi = points
                .iter()
                .find(|hi| (hi.level - (1.0 - lo.level)).abs() < 1e-9)?;
            let alpha = 2.0 * lo.level;
            Some(IntervalScore {
                coverage: 1.0 - alpha,
                value: interval_score(lo.value, hi.value, alpha, y),
            })
        })
        .collect()
}

/// What is reported beside the ranked score: the log score for named outcomes, the
/// interval scores for a number.
#[derive(Clone, Debug, PartialEq)]
pub enum Reported {
    Log(f64),
    Intervals(Vec<IntervalScore>),
    /// In the ranked loss's unit, at 80% and 50% coverage.
    DecimalIntervals([Decimal; 2]),
}

/// One forecast scored against what happened.
#[derive(Clone, Debug, PartialEq)]
pub struct Scored {
    pub rule: Rule,
    /// The only score anything is ranked on.
    pub ranked: Loss,
    /// Computed and reported; never ranked on.
    pub reported: Reported,
}

/// Score a distribution against a value. `None` when the value does not fit the shape.
pub fn score(distribution: &Distribution, value: &Value) -> Option<Scored> {
    let (rule, ranked) = ledger::score(distribution, value)?;
    let reported = match (distribution, value) {
        (Distribution::Outcomes(p), Value::Text(outcome)) => Reported::Log(log_score(p, outcome)),
        (Distribution::Quantiles { points, .. }, Value::Number(y)) => {
            Reported::Intervals(interval_scores(points, *y))
        }
        (Distribution::Decimal { points, .. }, Value::Decimal(d)) => {
            Reported::DecimalIntervals(d.amount.intervals(points))
        }
        _ => return None,
    };
    Some(Scored {
        rule,
        ranked,
        reported,
    })
}

/// Which of two scores is better, the lower first, on the ranked score alone. Scores on
/// different rules or with unlike decimal units do not compare.
pub fn rank(a: &Scored, b: &Scored) -> Option<Ordering> {
    if a.rule != b.rule {
        return None;
    }
    a.ranked.partial_cmp(&b.ranked)
}
