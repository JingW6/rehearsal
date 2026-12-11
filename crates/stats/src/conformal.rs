//! Adaptive conformal coverage (Gibbs and Candès 2021), which gives the display
//! threshold (§07 "Calibration": below demonstrated skill, the prediction is hidden).
//!
//! The score of a past forecast is one minus the probability it gave what happened. At
//! each step the threshold is the conformal quantile of the scores before it, at level
//! `1 - alpha_t`; a miss is a score above it; then
//! `alpha_{t+1} = alpha_t + step * (target - miss)`, so the miss rate is pulled back to
//! the target when the error rate shifts. The display threshold is the threshold after
//! the last forecast, read as a probability: a prediction whose probability is at or
//! under it is not shown, because the outcome it rules out cannot yet be ruled out at the
//! target coverage.

use std::collections::BTreeMap;

/// The share of misses aimed at: predictions shown are meant to hold 80% of the time.
pub const TARGET: f64 = 0.2;
/// How far one miss or hit moves `alpha`.
pub const STEP: f64 = 0.01;

/// The score of one forecast: one minus the probability it gave what happened.
pub fn score(p: &BTreeMap<String, f64>, outcome: &str) -> f64 {
    1.0 - p.get(outcome).copied().unwrap_or(0.0)
}

/// The settings: the target share of misses, and the step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adaptive {
    pub target: f64,
    pub step: f64,
}

impl Default for Adaptive {
    fn default() -> Self {
        Adaptive {
            target: TARGET,
            step: STEP,
        }
    }
}

/// One forecast in order: the `alpha` it was read at, the threshold then (kept within
/// 0 to 1), and whether its score was above it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub alpha: f64,
    pub threshold: f64,
    pub missed: bool,
}

/// What a run over past forecasts gives.
#[derive(Clone, Debug, PartialEq)]
pub struct Coverage {
    pub steps: Vec<Step>,
    /// `alpha` after the last forecast.
    pub alpha: f64,
    /// Predictions at or under this probability are not shown.
    pub display_threshold: f64,
}

impl Coverage {
    pub fn shows(&self, probability: f64) -> bool {
        probability > self.display_threshold
    }
}

impl Adaptive {
    /// Run over the scores of past forecasts, oldest first.
    pub fn run(&self, scores: &[f64]) -> Coverage {
        let mut past: Vec<f64> = Vec::with_capacity(scores.len());
        let mut alpha = self.target;
        let mut steps = Vec::with_capacity(scores.len());
        for &s in scores {
            let q = conformal_quantile(&past, alpha);
            let missed = s > q;
            steps.push(Step {
                alpha,
                threshold: q.clamp(0.0, 1.0),
                missed,
            });
            alpha += self.step * (self.target - f64::from(u8::from(missed)));
            past.insert(past.partition_point(|v| *v <= s), s);
        }
        Coverage {
            steps,
            alpha,
            display_threshold: conformal_quantile(&past, alpha).clamp(0.0, 1.0),
        }
    }
}

/// The `ceil((1 - alpha)(n + 1))`-th smallest of `n` sorted scores: infinite above when
/// there are too few to say, infinite below when `alpha` reaches 1.
fn conformal_quantile(sorted: &[f64], alpha: f64) -> f64 {
    let n = sorted.len();
    let k = ((1.0 - alpha) * (n as f64 + 1.0)).ceil();
    if k > n as f64 {
        f64::INFINITY
    } else if k <= 0.0 {
        f64::NEG_INFINITY
    } else {
        sorted[k as usize - 1]
    }
}
