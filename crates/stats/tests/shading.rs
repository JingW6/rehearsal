//! Done when 2: each scoring rule passes the shading test. Reporting anything other than
//! what is believed (a probability for named outcomes, a quantile or an interval for a
//! number) never scores better in expectation under that belief.

use std::collections::BTreeMap;

use kernel::questions::{LEVELS, Quantile};
use proptest::prelude::*;
use stats::scores::{brier, interval_score, log_score, pinball};

type Probs = BTreeMap<String, f64>;

/// The expected score of reporting `report` when the outcome falls as `belief` says.
fn expected(rule: impl Fn(&Probs, &str) -> f64, belief: &Probs, report: &Probs) -> f64 {
    belief.iter().map(|(y, p)| p * rule(report, y)).sum()
}

/// A belief over a few named values: each value with its probability, sorted by value.
type Belief = Vec<(f64, f64)>;

/// The lower `tau`-quantile of a belief: the least value with at least `tau` of the mass
/// at or below it. It minimises the expected pinball loss at `tau`.
fn believed_quantile(belief: &Belief, tau: f64) -> f64 {
    let mut mass = 0.0;
    for (v, p) in belief {
        mass += p;
        if mass >= tau - 1e-12 {
            return *v;
        }
    }
    belief.last().unwrap().0
}

fn mean_over(belief: &Belief, f: impl Fn(f64) -> f64) -> f64 {
    belief.iter().map(|(v, p)| p * f(*v)).sum()
}

fn simplex(k: std::ops::RangeInclusive<usize>) -> impl Strategy<Value = Probs> {
    prop::collection::vec(0.001f64..1.0, k).prop_map(|w| {
        let total: f64 = w.iter().sum();
        w.iter()
            .enumerate()
            .map(|(i, x)| (format!("o{i}"), x / total))
            .collect()
    })
}

/// A belief and a report over the same outcomes.
fn belief_and_report() -> impl Strategy<Value = (Probs, Probs)> {
    (2usize..=5).prop_flat_map(|k| (simplex(k..=k), simplex(k..=k)))
}

fn belief_over_values() -> impl Strategy<Value = Belief> {
    prop::collection::vec((-50.0f64..50.0, 0.001f64..1.0), 1..8).prop_map(|mut points| {
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        points.dedup_by(|a, b| a.0 == b.0);
        let total: f64 = points.iter().map(|p| p.1).sum();
        points.into_iter().map(|(v, p)| (v, p / total)).collect()
    })
}

const SLACK: f64 = 1e-9;

proptest! {
    #[test]
    fn brier_cannot_be_beaten_by_shading((belief, report) in belief_and_report()) {
        let honest = expected(brier, &belief, &belief);
        prop_assert!(expected(brier, &belief, &report) >= honest - SLACK);
    }

    #[test]
    fn the_log_score_cannot_be_beaten_by_shading((belief, report) in belief_and_report()) {
        let honest = expected(log_score, &belief, &belief);
        prop_assert!(expected(log_score, &belief, &report) >= honest - SLACK);
    }

    #[test]
    fn pinball_loss_cannot_be_beaten_by_shading(
        belief in belief_over_values(),
        report in prop::collection::vec(-60.0f64..60.0, 5),
    ) {
        let mut report = report;
        report.sort_by(f64::total_cmp);
        let points = |values: &[f64]| -> Vec<Quantile> {
            LEVELS.iter().zip(values).map(|(&level, &value)| Quantile { level, value }).collect()
        };
        let honest: Vec<f64> = LEVELS.iter().map(|t| believed_quantile(&belief, *t)).collect();
        let truthful = mean_over(&belief, |y| pinball(&points(&honest), y));
        prop_assert!(mean_over(&belief, |y| pinball(&points(&report), y)) >= truthful - SLACK);
    }

    #[test]
    fn the_interval_score_cannot_be_beaten_by_shading(
        belief in belief_over_values(),
        ends in (-60.0f64..60.0, -60.0f64..60.0),
        alpha in prop::sample::select(vec![0.2, 0.5]),
    ) {
        let (low, high) = if ends.0 <= ends.1 { ends } else { (ends.1, ends.0) };
        let (l, h) = (believed_quantile(&belief, alpha / 2.0), believed_quantile(&belief, 1.0 - alpha / 2.0));
        let truthful = mean_over(&belief, |y| interval_score(l, h, alpha, y));
        prop_assert!(mean_over(&belief, |y| interval_score(low, high, alpha, y)) >= truthful - SLACK);
    }
}

/// The check has teeth: the linear score, one minus the probability given to what
/// happened, is improper, and reporting certainty in the likelier outcome beats honesty.
#[test]
fn the_shading_check_catches_an_improper_rule() {
    let linear = |p: &Probs, y: &str| 1.0 - p.get(y).copied().unwrap_or(0.0);
    let probs = |a: f64| -> Probs { [("yes".to_owned(), a), ("no".to_owned(), 1.0 - a)].into() };
    let (belief, shaded) = (probs(0.7), probs(1.0));
    assert!(expected(linear, &belief, &shaded) < expected(linear, &belief, &belief) - SLACK);
    // The same shading is caught by the rules that are used.
    assert!(expected(brier, &belief, &shaded) > expected(brier, &belief, &belief));
    assert!(expected(log_score, &belief, &shaded) > expected(log_score, &belief, &belief));
}
