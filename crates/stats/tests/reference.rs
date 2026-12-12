//! Done when 1 and 4: results match reference values stored as fixtures, computed once
//! by `tests/fixtures/make.py` with numpy, scipy, scikit-learn, lifelines and
//! scoringrules. The conformal threshold matches on a fixture whose error rate shifts
//! halfway.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use kernel::nouns::Value;
use kernel::questions::{Distribution, Quantile};
use serde::Deserialize;
use stats::calibrate::{Isotonic, Platt, calibration_error};
use stats::conformal::{self, Adaptive};
use stats::logistic;
use stats::resample::{mean_interval, paired_gap};
use stats::scores::{self, Reported, brier, interval_scores, log_score, pinball};
use stats::shrink::shrink;
use stats::survival::{Survival, Timing, Wait};

#[derive(Deserialize)]
struct Reference {
    scores: Scores,
    logistic: LogisticCase,
    survival: SurvivalCase,
    platt: PlattCase,
    isotonic: IsotonicCase,
    calibration_error: ErrorCase,
    shrink: Vec<ShrinkCase>,
    bootstrap: BootCase,
    paired_gap: GapCase,
    conformal: ConformalCase,
}

#[derive(Deserialize)]
struct Scores {
    outcomes: Vec<OutcomeCase>,
    quantiles: Vec<QuantileCase>,
}

#[derive(Deserialize)]
struct OutcomeCase {
    p: BTreeMap<String, f64>,
    outcome: String,
    brier: f64,
    log: f64,
}

#[derive(Deserialize)]
struct QuantileCase {
    points: Vec<(f64, f64)>,
    y: f64,
    pinball: f64,
    intervals: Vec<IntervalCase>,
}

#[derive(Deserialize)]
struct IntervalCase {
    coverage: f64,
    score: f64,
}

#[derive(Deserialize)]
struct LogisticCase {
    x: Vec<Vec<f64>>,
    y: Vec<bool>,
    fits: Vec<LogisticFit>,
}

#[derive(Deserialize)]
struct LogisticFit {
    alpha: f64,
    intercept: f64,
    coefs: Vec<f64>,
}

#[derive(Deserialize)]
struct SurvivalCase {
    durations: Vec<f64>,
    observed: Vec<bool>,
    timeline: Vec<f64>,
    survival: Vec<f64>,
    median: Option<f64>,
    quantiles: Vec<SurvivalQuantile>,
    window: f64,
    timing: TimingCase,
}

#[derive(Deserialize)]
struct SurvivalQuantile {
    survival: f64,
    time: Option<f64>,
}

#[derive(Deserialize)]
struct TimingCase {
    reply: f64,
    knots: Vec<f64>,
}

#[derive(Deserialize)]
struct PlattCase {
    p: Vec<f64>,
    y: Vec<bool>,
    clip: f64,
    a: f64,
    b: f64,
}

#[derive(Deserialize)]
struct IsotonicCase {
    p: Vec<f64>,
    y: Vec<bool>,
    at: Vec<f64>,
    mapped: Vec<f64>,
}

#[derive(Deserialize)]
struct ErrorCase {
    p: Vec<f64>,
    y: Vec<bool>,
    bins: usize,
    value: f64,
}

#[derive(Deserialize)]
struct ShrinkCase {
    value: f64,
    anchor: f64,
    scored: usize,
    shrunk: f64,
}

#[derive(Deserialize)]
struct BootCase {
    values: Vec<f64>,
    level: f64,
    low: f64,
    high: f64,
}

#[derive(Deserialize)]
struct GapCase {
    a: Vec<f64>,
    b: Vec<f64>,
    level: f64,
    low: f64,
    high: f64,
}

#[derive(Deserialize)]
struct ConformalCase {
    target: f64,
    step: f64,
    forecasts: Vec<ConformalForecast>,
    scores: Vec<f64>,
    alpha: Vec<f64>,
    threshold: Vec<f64>,
    missed: Vec<bool>,
    final_alpha: f64,
    display_threshold: f64,
    threshold_at_half: f64,
}

#[derive(Deserialize)]
struct ConformalForecast {
    p: BTreeMap<String, f64>,
    outcome: String,
}

static REF: LazyLock<Reference> = LazyLock::new(|| {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("reference.json is there"))
        .expect("reference.json parses")
});

fn close(what: &str, got: f64, want: f64, tolerance: f64) {
    assert!(
        (got - want).abs() <= tolerance,
        "{what}: got {got}, the reference is {want} (tolerance {tolerance})"
    );
}

fn quantiles(points: &[(f64, f64)]) -> Vec<Quantile> {
    points
        .iter()
        .map(|&(level, value)| Quantile { level, value })
        .collect()
}

#[test]
fn scores_match_the_reference() {
    for (i, c) in REF.scores.outcomes.iter().enumerate() {
        close(
            &format!("brier {i}"),
            brier(&c.p, &c.outcome),
            c.brier,
            1e-12,
        );
        close(
            &format!("log {i}"),
            log_score(&c.p, &c.outcome),
            c.log,
            1e-12,
        );
    }
    for (i, c) in REF.scores.quantiles.iter().enumerate() {
        let points = quantiles(&c.points);
        close(
            &format!("pinball {i}"),
            pinball(&points, c.y),
            c.pinball,
            1e-12,
        );
        let got = interval_scores(&points, c.y);
        assert_eq!(got.len(), c.intervals.len(), "interval scores for case {i}");
        for (g, want) in got.iter().zip(&c.intervals) {
            close(&format!("coverage {i}"), g.coverage, want.coverage, 1e-9);
            close(&format!("interval score {i}"), g.value, want.score, 1e-12);
        }
    }
}

#[test]
fn a_forecast_is_ranked_on_brier_or_pinball_and_reported_with_log_or_interval_scores() {
    let c = &REF.scores.outcomes[0];
    let scored = scores::score(
        &Distribution::Outcomes(c.p.clone()),
        &Value::Text(c.outcome.clone()),
    )
    .expect("an outcome scores");
    assert_eq!(scored.ranked.as_number().unwrap(), brier(&c.p, &c.outcome));
    assert_eq!(scored.reported, Reported::Log(log_score(&c.p, &c.outcome)));

    let q = &REF.scores.quantiles[0];
    let d = Distribution::Quantiles {
        unit: "days".into(),
        points: quantiles(&q.points),
    };
    let scored = scores::score(&d, &Value::Number(q.y)).expect("a number scores");
    assert_eq!(
        scored.ranked.as_number().unwrap(),
        pinball(&quantiles(&q.points), q.y)
    );
    assert!(matches!(scored.reported, Reported::Intervals(ref v) if v.len() == 2));
}

#[test]
fn ranking_follows_brier_where_the_log_score_disagrees() {
    // What happened is "b". The bold forecast gives it a little more, and puts the rest
    // on one wrong outcome. The log score reads only the probability of what happened,
    // so it prefers the bold one; Brier also counts the rest, and prefers the hedge.
    let p = |a: f64, b: f64, c: f64| -> BTreeMap<String, f64> {
        [("a", a), ("b", b), ("c", c)]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect()
    };
    let hedge = Distribution::Outcomes(p(0.3, 0.4, 0.3));
    let bold = Distribution::Outcomes(p(0.54, 0.45, 0.01));
    let happened = Value::Text("b".into());
    let h = scores::score(&hedge, &happened).unwrap();
    let b = scores::score(&bold, &happened).unwrap();
    let (Reported::Log(hl), Reported::Log(bl)) = (&h.reported, &b.reported) else {
        unreachable!()
    };
    assert!(bl < hl, "the log score prefers the bold forecast here");
    assert!(h.ranked < b.ranked, "Brier prefers the hedge here");
    assert_eq!(scores::rank(&h, &b), Some(std::cmp::Ordering::Less));
}

#[test]
fn logistic_fits_match_the_reference() {
    let c = &REF.logistic;
    for want in &c.fits {
        let got = logistic::fit(&c.x, &c.y, want.alpha).expect("it fits");
        close(
            &format!("intercept at alpha {}", want.alpha),
            got.intercept,
            want.intercept,
            1e-6,
        );
        for (k, (g, w)) in got.coefs.iter().zip(&want.coefs).enumerate() {
            close(
                &format!("coefficient {k} at alpha {}", want.alpha),
                *g,
                *w,
                1e-6,
            );
        }
    }
}

#[test]
fn kaplan_meier_matches_lifelines() {
    let c = &REF.survival;
    let waits: Vec<Wait> = c
        .durations
        .iter()
        .zip(&c.observed)
        .map(|(&duration, &observed)| Wait { duration, observed })
        .collect();
    let curve = Survival::fit(&waits).expect("it fits");
    for (t, s) in c.timeline.iter().zip(&c.survival) {
        close(&format!("survival at {t}"), curve.at(*t), *s, 1e-12);
    }
    assert_eq!(curve.median(), c.median);
    for q in &c.quantiles {
        assert_eq!(
            curve.time_at(q.survival),
            q.time,
            "time at survival {}",
            q.survival
        );
    }

    let timing = Timing::fit(&waits, c.window).expect("it fits");
    close(
        "reply inside the window",
        timing.reply,
        c.timing.reply,
        1e-12,
    );
    assert_eq!(timing.knots.to_vec(), c.timing.knots);
}

#[test]
fn calibration_maps_match_the_reference() {
    assert_eq!(REF.platt.clip, stats::calibrate::CLIP);
    let platt = Platt::fit(&REF.platt.p, &REF.platt.y).expect("it fits");
    close("platt a", platt.a, REF.platt.a, 1e-9);
    close("platt b", platt.b, REF.platt.b, 1e-9);

    let iso = Isotonic::fit(&REF.isotonic.p, &REF.isotonic.y).expect("it fits");
    for (x, want) in REF.isotonic.at.iter().zip(&REF.isotonic.mapped) {
        close(&format!("isotonic at {x}"), iso.map(*x), *want, 1e-12);
    }

    let e = &REF.calibration_error;
    close(
        "calibration error",
        calibration_error(&e.p, &e.y, e.bins).unwrap(),
        e.value,
        1e-12,
    );
}

#[test]
fn shrinking_matches_the_reference() {
    for c in &REF.shrink {
        close(
            &format!("shrunk after {} scored", c.scored),
            shrink(c.value, c.anchor, c.scored),
            c.shrunk,
            1e-15,
        );
    }
}

// The reference intervals come from scipy with 400,000 resamples; these draw from the
// kernel's own seeded generator, so they agree to within the resampling noise.
const RESAMPLES: usize = 40_000;

#[test]
fn resampled_intervals_match_the_reference() {
    let b = &REF.bootstrap;
    let got = mean_interval(&b.values, b.level, RESAMPLES, 7).unwrap();
    let width = b.high - b.low;
    close("bootstrap low", got.low, b.low, 0.02 * width);
    close("bootstrap high", got.high, b.high, 0.02 * width);

    let g = &REF.paired_gap;
    let got = paired_gap(&g.a, &g.b, g.level, RESAMPLES, 7).unwrap();
    let width = g.high - g.low;
    close("paired gap low", got.low, g.low, 0.02 * width);
    close("paired gap high", got.high, g.high, 0.02 * width);
    assert!(
        got.clear_of_zero(),
        "the strong behaviour clears the weak one at 90%"
    );
}

#[test]
fn the_conformal_threshold_matches_the_reference_when_the_error_rate_shifts_halfway() {
    let c = &REF.conformal;
    let scores: Vec<f64> = c
        .forecasts
        .iter()
        .map(|f| conformal::score(&f.p, &f.outcome))
        .collect();
    for (t, (got, want)) in scores.iter().zip(&c.scores).enumerate() {
        close(&format!("score {t}"), *got, *want, 1e-15);
    }
    let run = Adaptive {
        target: c.target,
        step: c.step,
    }
    .run(&scores);
    for (t, step) in run.steps.iter().enumerate() {
        assert_eq!(step.alpha, c.alpha[t], "alpha at forecast {t}");
        assert_eq!(step.threshold, c.threshold[t], "threshold at forecast {t}");
        assert_eq!(step.missed, c.missed[t], "miss at forecast {t}");
    }
    assert_eq!(run.alpha, c.final_alpha);
    assert_eq!(run.display_threshold, c.display_threshold);

    // When the forecaster starts guessing, the threshold rises and fewer predictions show.
    assert!(run.display_threshold > c.threshold_at_half + 0.1);
    let shown = |cov: &[f64]| cov.iter().filter(|p| run.shows(**p)).count();
    let tops: Vec<f64> = c
        .forecasts
        .iter()
        .map(|f| f.p.values().copied().fold(0.0, f64::max))
        .collect();
    assert!(shown(&tops) < tops.iter().filter(|p| **p > c.threshold_at_half).count());
}
