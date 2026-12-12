//! Decimal outcomes and point forecasts must compare in their declared unit (#62).
use kernel::nouns::Value;
use kernel::questions::{AnswerShape, Distribution, Quantile};
use serde_json::json;
use stats::scores::{rank, score};
use std::cmp::Ordering;

fn points(unit: &str, values: [&str; 5]) -> Distribution {
    serde_json::from_value(json!({"decimal":{"unit":unit, "points":values}})).unwrap()
}

fn amount(unit: &str, value: &str) -> Value {
    serde_json::from_value(json!({"unit":unit, "amount":value})).unwrap()
}

#[test]
fn pinball_ranks_the_exact_difference_only_in_the_same_unit() {
    let usd = amount("USD", "9007199254740993");
    let quote = |unit| {
        points(
            unit,
            [
                "-2.50",
                "0.10",
                "9007199254740992",
                "9007199254740993",
                "9007199254740994",
            ],
        )
    };
    let a = score(&quote("USD"), &usd).unwrap();
    // (0.10 * (y + 2.5) + 0.25 * (y - 0.1) + 0.50 + 0 + 0.10) / 5.
    assert_eq!(
        serde_json::to_value(&a.ranked).unwrap(),
        json!({"unit":"USD", "amount":"630503947831869.675"})
    );
    let b = score(
        &points(
            "USD",
            [
                "-2.50",
                "0.10",
                "9007199254740992.00000000000000000001",
                "9007199254740993",
                "9007199254740994",
            ],
        ),
        &usd,
    )
    .unwrap();
    assert_eq!(rank(&a, &b), Some(Ordering::Greater));
    let eur = score(&quote("EUR"), &amount("EUR", "9007199254740993")).unwrap();
    assert_eq!(rank(&a, &eur), None);
    assert!(kernel::ledger::Loss::mean([&a.ranked, &eur.ranked]).is_none());
    assert_eq!(amount("USD", "-1.050"), amount("USD", "-1.05"));
    assert_ne!(amount("USD", "-1.050"), amount("EUR", "-1.05"));
    let stats::scores::Reported::DecimalIntervals(intervals) = &a.reported else {
        panic!("exact interval scores")
    };
    assert_eq!(
        serde_json::to_value(intervals).unwrap(),
        json!(["9007199254740996.5", "9007199254740992.9"])
    );
    assert!(score(&quote("EUR"), &usd).is_none());
    assert!(score(&quote("USD"), &Value::Number(3.0)).is_none());
    assert!(score(&quote("USD"), &Value::Text("3".into())).is_none());

    let days = Distribution::Quantiles {
        unit: "days".into(),
        points: vec![Quantile {
            level: 0.5,
            value: 4.5,
        }],
    };
    let ordinary = score(&days, &Value::Number(1.5)).unwrap();
    assert_eq!(serde_json::to_value(&ordinary.ranked).unwrap(), json!(1.5));
    assert_eq!(rank(&ordinary, &a), None);
}

#[test]
fn a_reported_mean_can_round_without_tying_the_actual_ranking() {
    use kernel::ledger::Loss;
    let loss =
        |s: &str| -> Loss { serde_json::from_value(json!({"unit":"USD", "amount":s})).unwrap() };
    let zero = loss("0");
    let mean = Loss::mean([&zero, &zero, &loss("1")]).unwrap();
    let printed = loss("0.333333333333");
    assert_eq!(mean.to_string(), printed.to_string());
    assert!(mean > printed);
    assert!(mean < loss("0.333333333334"));
}

#[test]
fn a_decimal_question_requires_well_formed_ordered_decimal_points() {
    let shape = AnswerShape::Number {
        unit: "decimal:USD".into(),
    };
    let good = points("USD", ["-10", "-2", "0.010", "0.01", "12.34"]);
    assert!(good.problems(&shape).is_empty());
    let crossed = points(
        "USD",
        [
            "0",
            "1",
            "9007199254740993",
            "9007199254740992",
            "9007199254740994",
        ],
    );
    assert!(!crossed.problems(&shape).is_empty());
    assert!(score(&crossed, &amount("USD", "0")).is_none());
    assert!(!points("EUR", ["0"; 5]).problems(&shape).is_empty());
    for invalid in ["", "usd", " US", "$", "EURO"] {
        let malformed = AnswerShape::Number {
            unit: format!("decimal:{invalid}"),
        };
        assert!(!points(invalid, ["0"; 5]).problems(&malformed).is_empty());
    }
    let float = Distribution::Quantiles {
        unit: "decimal:USD".into(),
        points: vec![Quantile {
            level: 0.5,
            value: 2.0,
        }],
    };
    assert!(!float.problems(&shape).is_empty());
    for bad in [
        json!("1e2"),
        json!("1."),
        json!("+01"),
        json!("NaN"),
        json!("1,000"),
        json!(0.1),
    ] {
        assert!(
            serde_json::from_value::<Distribution>(
                json!({"decimal":{"unit":"USD","points":["0",bad,"2","3","4"]}})
            )
            .is_err()
        );
    }
}
