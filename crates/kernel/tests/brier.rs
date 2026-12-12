//! Issue #58, the convention: the Brier score is half the squared error summed over the
//! named outcomes. For a yes or no question that is (p − y)², so the design's 80% that
//! came true scores 0.04 and the live fixture's 62% scores 0.1444. A score stored under
//! the first convention, which did not halve, keeps the rule name it was stored with and
//! is read halved.

use std::collections::BTreeMap;

use kernel::ledger::{Loss, Rule, Score, brier, score};
use kernel::nouns::{ForecastId, Time, Value};
use kernel::questions::{Distribution, Quantile};
use proptest::prelude::*;

fn yes(p: f64) -> BTreeMap<String, f64> {
    BTreeMap::from([("yes".into(), p), ("no".into(), 1.0 - p)])
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-12
}

#[test]
fn a_yes_or_no_forecast_scores_the_square_of_its_miss() {
    // The design's worked example (§07 step 4, §09 Ledger): 80%, and she replied.
    let s = brier(&yes(0.8), "yes");
    assert!(close(s, 0.04), "80% that came true scored {s}");
    // The live fixture: 62% that Maya replies, and she did; 27% that Dan does, and he
    // did not.
    let s = brier(&yes(0.62), "yes");
    assert!(close(s, 0.1444), "62% that came true scored {s}");
    let s = brier(&yes(0.27), "no");
    assert!(close(s, 0.0729), "27% that did not come true scored {s}");
    // The design's other rows: 45% yes, 35% no, 20% yes, 60% no.
    for (p, found, want) in [
        (0.45, "yes", 0.3025),
        (0.35, "no", 0.1225),
        (0.2, "yes", 0.64),
        (0.6, "no", 0.36),
    ] {
        let s = brier(&yes(p), found);
        assert!(close(s, want), "{p} then {found} scored {s}, not {want}");
    }
    // Even odds score 0.25 whatever happens. All on the wrong answer scores 1.
    assert!(close(brier(&yes(0.5), "no"), 0.25));
    assert!(close(brier(&yes(0.0), "yes"), 1.0));
}

proptest! {
    #[test]
    fn with_two_outcomes_it_is_p_minus_y_squared_for_either_outcome(
        p in 0.0..=1.0f64,
        happened in any::<bool>(),
    ) {
        let found = if happened { "yes" } else { "no" };
        let y = f64::from(u8::from(happened));
        prop_assert!(close(brier(&yes(p), found), (p - y).powi(2)));
        // Named the other way round, the same forecast scores the same.
        let flipped = BTreeMap::from([("no".into(), 1.0 - p), ("yes".into(), p)]);
        prop_assert!(close(brier(&flipped, found), (p - y).powi(2)));
    }
}

#[test]
fn named_outcomes_score_from_0_to_1_however_many_there_are() {
    let p = BTreeMap::from([
        ("agree".to_owned(), 0.5),
        ("ask".to_owned(), 0.3),
        ("refuse".to_owned(), 0.2),
    ]);
    // ½ × (0.5² + 0.7² + 0.2²).
    assert!(close(brier(&p, "ask"), 0.39), "{}", brier(&p, "ask"));
    let sure = BTreeMap::from([
        ("agree".to_owned(), 1.0),
        ("ask".to_owned(), 0.0),
        ("refuse".to_owned(), 0.0),
    ]);
    assert!(close(brier(&sure, "agree"), 0.0));
    assert!(close(brier(&sure, "refuse"), 1.0));
    // An outcome the forecast left out counts as given nothing.
    let without = BTreeMap::from([("agree".to_owned(), 1.0)]);
    assert!(close(brier(&without, "refuse"), 1.0));
}

#[test]
fn the_kernel_scores_named_outcomes_under_the_current_rule_name() {
    let (rule, s) = score(
        &Distribution::Outcomes(yes(0.8)),
        &Value::Text("yes".into()),
    )
    .unwrap();
    assert_eq!(rule, Rule::Brier);
    assert!(close(s.as_number().unwrap(), 0.04), "{s}");
    let (rule, _) = score(
        &Distribution::Quantiles {
            unit: "days".into(),
            points: vec![Quantile {
                level: 0.5,
                value: 3.0,
            }],
        },
        &Value::Number(4.0),
    )
    .unwrap();
    assert_eq!(rule, Rule::Pinball);
}

#[test]
fn the_rule_name_stored_with_a_score_says_which_convention_it_was_computed_under() {
    let name = |r: Rule| serde_json::to_value(r).unwrap();
    assert_eq!(name(Rule::Brier), "brier_v2");
    assert_eq!(name(Rule::Pinball), "pinball");
    // Every score stored before this convention says "brier".
    assert_eq!(name(Rule::BrierSummed), "brier");
    let read: Rule = serde_json::from_value("brier".into()).unwrap();
    assert_eq!(read, Rule::BrierSummed);
}

fn stored(rule: Rule, value: f64, baselines: [f64; 3]) -> Score {
    Score {
        id: "score-1".into(),
        forecast: ForecastId::new("fc-1"),
        of: "res-1".into(),
        rule,
        value: Loss::Number(value),
        baselines: ["global_base_rate", "last_outcome", "past_frequency"]
            .into_iter()
            .map(str::to_owned)
            .zip(baselines.map(Loss::Number))
            .collect(),
        setup: "setup-1".into(),
        recorded_at: Time(1_000),
    }
}

#[test]
fn a_score_stored_under_the_first_convention_is_read_halved_and_named_as_now() {
    // 62% that came true, as the first convention stored it: (0.62 − 1)² + (0.38 − 0)².
    let first = stored(Rule::BrierSummed, 0.2888, [0.5, 1.28, 0.32]);
    let now = first.clone().restated();
    assert_eq!(now.rule, Rule::Brier);
    assert!(
        close(now.value.as_number().unwrap(), 0.1444),
        "{}",
        now.value
    );
    for (name, want) in [
        ("global_base_rate", 0.25),
        ("last_outcome", 0.64),
        ("past_frequency", 0.16),
    ] {
        assert!(
            close(now.baselines[name].as_number().unwrap(), want),
            "{name}: {now:?}"
        );
    }
    // The same row: the stored row it reads is not replaced.
    assert_eq!(
        (&now.id, &now.forecast, &now.of, &now.setup, now.recorded_at),
        (
            &first.id,
            &first.forecast,
            &first.of,
            &first.setup,
            first.recorded_at
        )
    );

    // A score under the current rule, and a pinball loss, read as stored.
    let current = stored(Rule::Brier, 0.1444, [0.25, 0.64, 0.16]);
    assert_eq!(current.clone().restated(), current);
    let pinball = stored(Rule::Pinball, 193.3, [250.0, 50.0, 250.0]);
    assert_eq!(pinball.clone().restated(), pinball);
}
