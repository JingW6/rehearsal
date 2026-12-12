//! The ladder (Builds 2, 3, 4, 10, 11; done when 4): assumed, fitted, voice, with one
//! active behaviour per variable; promotion on 30 scored forecasts of a template for the
//! entity (3, shown as thin, for a question that settles less than once a month) with
//! the paired Brier gap clear of zero at 90%; immediate demotion, and 4 weeks before the
//! next promotion; the stated figure kept beside the fitted one for a month; and a rule,
//! never promoted or demoted, flagged when its output stops matching the records.

mod support;

use kernel::ledger::BehaviourKey;
use kernel::nouns::{KindId, Span, Time, Value};
use kernel::schema::{Grounding, Schema};
use learn::{Class, Learn, Move};
use scoring::ledger::PAST_FREQUENCY;
use store::Db;
use support::*;

const ASSUMED: &str = "people/reply-assumed";
const FITTED: &str = "people/reply-fitted";
const VOICE: &str = "people/reply-voice";
const RULE: &str = "people/balance-rule";
const VAR: &str = "replies";

fn the_schema() -> Schema {
    let mut assumed = behaviour(ASSUMED, variable(VAR), Grounding::Assumed, "assumed_rate");
    assumed.assumed = Some(assumed_range(2.0, 4.0, 8.0));
    schema(vec![
        assumed,
        behaviour(FITTED, variable(VAR), Grounding::Fitted, "base_rate"),
        behaviour(VOICE, variable(VAR), Grounding::Voice, "persona"),
    ])
}

fn k(c: Class) -> BehaviourKey {
    match c {
        Class::Assumed => key(ASSUMED, Grounding::Assumed, "assumed_rate"),
        Class::Fitted => key(FITTED, Grounding::Fitted, "base_rate"),
        Class::Voice => key(VOICE, Grounding::Voice, "persona"),
    }
}

fn kind() -> KindId {
    KindId::new(PERSON)
}

/// Questions about `who`, settled at `at`: each forecast under every class given with
/// the score given, and the past-frequency baseline `past`. The `i`th question opened
/// `i + 1` seconds before.
fn questions(db: &Db, who: &str, at: Time, scores: &[(Class, &[f64])], past: f64) {
    let n = scores[0].1.len();
    let mut rows = Vec::new();
    for i in 0..n {
        let opened = at.plus(Span(-(i as i64) - 1));
        for (class, values) in scores {
            let f = forecast(REPLY, who, opened, at, yes_no(0.5), vec![k(*class)]);
            rows.extend(scored(&f, yes(), at, values[i], &[(PAST_FREQUENCY, past)]));
        }
    }
    append(db, at, rows);
}

fn evaluate(db: &Db, schema: &Schema, who: &str, at: Time) -> Move {
    Learn::open(db)
        .unwrap()
        .evaluate(
            schema,
            &ledger(db, at),
            &e(who),
            &kind(),
            &variable(VAR),
            at,
        )
        .unwrap()
}

fn class(db: &Db, schema: &Schema, who: &str, at: Time) -> Class {
    Learn::open(db)
        .unwrap()
        .standing(schema, &e(who), &kind(), &variable(VAR), at)
        .unwrap()
        .unwrap()
        .class
}

fn held(m: &Move) -> &str {
    match m {
        Move::Held { why } => why,
        other => panic!("expected no move, got {other:?}"),
    }
}

const T0: &str = "2026-09-01T09:00:00Z";

#[test]
fn one_behaviour_is_active_per_variable_for_each_entity() {
    let db = folder("ladder-active");
    let s = the_schema();
    let learn = Learn::open(&db).unwrap();
    let active = |who: &str, at: Time| {
        learn
            .active(&s, &e(who), &kind(), &variable(VAR), at)
            .unwrap()
            .unwrap()
    };
    assert_eq!(
        active(MAYA, t(T0)),
        b(ASSUMED),
        "every entity starts at the lowest rung"
    );
    questions(
        &db,
        MAYA,
        t(T0),
        &[(Class::Assumed, &[0.5; 30]), (Class::Fitted, &[0.1; 30])],
        0.5,
    );
    assert!(matches!(
        evaluate(&db, &s, MAYA, t(T0)),
        Move::Promoted { .. }
    ));
    // Maya's variable is now fitted, and only fitted; Odile's is still assumed.
    assert_eq!(active(MAYA, t(T0)), b(FITTED));
    assert_eq!(active(ODILE, t(T0)), b(ASSUMED));
}

#[test]
fn promotion_needs_thirty_scored_forecasts_of_the_template_for_the_entity() {
    let db = folder("ladder-thirty");
    let s = the_schema();
    questions(
        &db,
        MAYA,
        t(T0),
        &[(Class::Assumed, &[0.5; 29]), (Class::Fitted, &[0.1; 29])],
        0.5,
    );
    // Another person's forecasts do not count towards Maya's.
    questions(
        &db,
        ODILE,
        t(T0),
        &[(Class::Assumed, &[0.5; 5]), (Class::Fitted, &[0.1; 5])],
        0.5,
    );
    let why = evaluate(&db, &s, MAYA, t(T0)).clone();
    assert!(held(&why).contains("29 scored forecasts"), "{why:?}");
    assert_eq!(class(&db, &s, MAYA, t(T0)), Class::Assumed);

    let at = t(T0).plus(hours(1));
    questions(
        &db,
        MAYA,
        at,
        &[(Class::Assumed, &[0.5]), (Class::Fitted, &[0.1])],
        0.5,
    );
    match evaluate(&db, &s, MAYA, at) {
        Move::Promoted {
            from,
            to,
            scored,
            thin,
            gap,
            ..
        } => {
            assert_eq!(
                (from, to, scored, thin),
                (Class::Assumed, Class::Fitted, 30, false)
            );
            assert!(gap.low > 0.0);
        }
        other => panic!("expected a promotion, got {other:?}"),
    }
}

#[test]
fn promotion_needs_the_paired_gap_clear_of_zero_at_ninety_percent() {
    let db = folder("ladder-gap");
    let s = the_schema();
    // Fitted is better on average, by 0.017, but on a third of the questions it is worse:
    // the 90% interval of the gap reaches below zero.
    let assumed: Vec<f64> = (0..30)
        .map(|i| if i % 3 == 0 { 0.25 } else { 0.5 })
        .collect();
    let fitted = vec![0.4; 30];
    questions(
        &db,
        MAYA,
        t(T0),
        &[(Class::Assumed, &assumed), (Class::Fitted, &fitted)],
        0.5,
    );
    let m = evaluate(&db, &s, MAYA, t(T0));
    assert!(held(&m).contains("not clear of zero"), "{m:?}");
    assert_eq!(class(&db, &s, MAYA, t(T0)), Class::Assumed);
}

#[test]
fn a_question_that_settles_less_than_once_a_month_promotes_on_three_and_is_shown_thin() {
    let db = folder("ladder-thin");
    let s = the_schema();
    // One question every 40 days.
    let at = |i: i64| t(T0).plus(days(40 * i));
    for i in 0..2 {
        questions(
            &db,
            MAYA,
            at(i),
            &[(Class::Assumed, &[0.5]), (Class::Fitted, &[0.1])],
            0.5,
        );
    }
    let m = evaluate(&db, &s, MAYA, at(1));
    assert!(held(&m).contains("needs 3"), "{m:?}");
    questions(
        &db,
        MAYA,
        at(2),
        &[(Class::Assumed, &[0.5]), (Class::Fitted, &[0.1])],
        0.5,
    );
    assert!(matches!(
        evaluate(&db, &s, MAYA, at(2)),
        Move::Promoted {
            scored: 3,
            thin: true,
            ..
        }
    ));
    let standing = Learn::open(&db)
        .unwrap()
        .standing(&s, &e(MAYA), &kind(), &variable(VAR), at(2))
        .unwrap()
        .unwrap();
    assert!(standing.thin, "the promotion is shown as thin");
}

#[test]
fn demotion_is_immediate_and_a_promotion_after_it_waits_four_weeks() {
    let db = folder("ladder-dwell");
    let s = the_schema();
    // Fitted is promoted, scoring a little better than Maya's own past frequency.
    questions(
        &db,
        MAYA,
        t(T0),
        &[(Class::Assumed, &[0.5; 30]), (Class::Fitted, &[0.1; 30])],
        0.15,
    );
    assert!(matches!(
        evaluate(&db, &s, MAYA, t(T0)),
        Move::Promoted { .. }
    ));

    // A day later three forecasts tip its rolling score below the past frequency: it is
    // demoted at once, with no count to reach.
    let fell = t(T0).plus(days(1));
    questions(&db, MAYA, fell, &[(Class::Fitted, &[0.9; 3])], 0.1);
    assert!(matches!(
        evaluate(&db, &s, MAYA, fell),
        Move::Demoted {
            from: Class::Fitted,
            to: Class::Assumed,
            ..
        }
    ));
    assert_eq!(class(&db, &s, MAYA, fell), Class::Assumed);

    // Fitted beats assumed again at once, and goes on beating it; it waits 28 days.
    let mut at = fell;
    for day in [1, 7, 14, 27] {
        at = fell.plus(days(day));
        questions(
            &db,
            MAYA,
            at,
            &[(Class::Assumed, &[0.5; 30]), (Class::Fitted, &[0.1; 30])],
            0.5,
        );
        let m = evaluate(&db, &s, MAYA, at);
        assert!(held(&m).contains("waits 28 days"), "day {day}: {m:?}");
    }
    let after = fell.plus(days(28));
    assert!(after > at);
    assert!(matches!(
        evaluate(&db, &s, MAYA, after),
        Move::Promoted {
            to: Class::Fitted,
            ..
        }
    ));
}

#[test]
fn a_voice_that_falls_below_the_class_beneath_it_is_demoted_to_that_class() {
    let db = folder("ladder-voice");
    let s = the_schema();
    questions(
        &db,
        MAYA,
        t(T0),
        &[(Class::Assumed, &[0.5; 30]), (Class::Fitted, &[0.2; 30])],
        0.5,
    );
    evaluate(&db, &s, MAYA, t(T0));
    let at = t(T0).plus(hours(1));
    questions(
        &db,
        MAYA,
        at,
        &[(Class::Fitted, &[0.2; 30]), (Class::Voice, &[0.05; 30])],
        0.5,
    );
    assert!(matches!(
        evaluate(&db, &s, MAYA, at),
        Move::Promoted {
            to: Class::Voice,
            ..
        }
    ));
    let worse = t(T0).plus(hours(2));
    questions(
        &db,
        MAYA,
        worse,
        &[(Class::Fitted, &[0.2; 40]), (Class::Voice, &[0.6; 40])],
        0.5,
    );
    assert!(matches!(
        evaluate(&db, &s, MAYA, worse),
        Move::Demoted {
            from: Class::Voice,
            to: Class::Fitted,
            ..
        }
    ));
}

#[test]
fn after_a_promotion_the_stated_figure_is_kept_beside_the_fitted_one_for_a_month() {
    let db = folder("ladder-beside");
    let s = the_schema();
    let learn = Learn::open(&db).unwrap();
    // You stated your own figure for Maya, over the pack's.
    learn
        .set_assumed(
            &s,
            &b(ASSUMED),
            &e(MAYA),
            &assumed_range(3.0, 5.0, 9.0),
            t(T0),
        )
        .unwrap();
    let at = t(T0).plus(hours(1));
    questions(
        &db,
        MAYA,
        at,
        &[(Class::Assumed, &[0.5; 30]), (Class::Fitted, &[0.1; 30])],
        0.5,
    );
    assert!(matches!(evaluate(&db, &s, MAYA, at), Move::Promoted { .. }));
    let beside = |when: Time| {
        learn
            .beside(&s, &e(MAYA), &kind(), &variable(VAR), when)
            .unwrap()
    };
    let shown = beside(at.plus(days(29))).expect("kept beside the fitted figure");
    assert_eq!(shown.stated, assumed_range(3.0, 5.0, 9.0));
    assert_eq!((shown.assumed, shown.fitted), (b(ASSUMED), b(FITTED)));
    assert_eq!(beside(at.plus(days(30))), None, "for a month, not longer");
    // The figure itself is unchanged by the promotion.
    assert_eq!(
        learn
            .assumed(&s, &b(ASSUMED), &e(MAYA), at.plus(days(60)))
            .unwrap()
            .unwrap()
            .range,
        assumed_range(3.0, 5.0, 9.0)
    );
}

#[test]
fn a_rule_whose_output_stops_matching_the_records_is_flagged_and_stays_a_rule() {
    let db = folder("ladder-rule");
    // The balance is computed by a rule; an assumed and a fitted behaviour are scored
    // for it too, and fitted beats assumed by far.
    let s = schema(vec![
        behaviour(RULE, variable(VAR), Grounding::Rule, "sum"),
        behaviour(ASSUMED, variable(VAR), Grounding::Assumed, "assumed_rate"),
        behaviour(FITTED, variable(VAR), Grounding::Fitted, "base_rate"),
    ]);
    let rule = || vec![key(RULE, Grounding::Rule, "sum")];
    let at = t(T0);
    let reconciles = forecast(
        DELAY,
        MAYA,
        at.plus(Span(-1)),
        at,
        range(100.0, 100.0, 100.0),
        rule(),
    );
    let off = forecast(
        DELAY,
        MAYA,
        at.plus(Span(-2)),
        at,
        range(100.0, 100.0, 100.0),
        rule(),
    );
    let mut rows = settled(&reconciles, Value::Number(100.0), at, &[]);
    rows.extend(settled(&off, Value::Number(120.0), at, &[]));
    append(&db, at, rows);
    questions(
        &db,
        MAYA,
        at,
        &[(Class::Assumed, &[0.5; 30]), (Class::Fitted, &[0.1; 30])],
        0.5,
    );

    let learn = Learn::open(&db).unwrap();
    let raised = learn.check_rules(&ledger(&db, at), at).unwrap();
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(
        (raised[0].rule.clone(), raised[0].forecast.clone()),
        (b(RULE), off.id.clone())
    );
    assert!(raised[0].why.contains("120"), "{}", raised[0].why);
    // Flagged once, not again on the next check.
    assert!(learn.check_rules(&ledger(&db, at), at).unwrap().is_empty());
    assert_eq!(learn.rule_flags(&b(RULE)).unwrap().len(), 1);

    // It stays the rule: never promoted, never demoted.
    let m = evaluate(&db, &s, MAYA, at);
    assert!(held(&m).contains("a rule computes it"), "{m:?}");
    assert_eq!(
        learn
            .active(&s, &e(MAYA), &kind(), &variable(VAR), at)
            .unwrap(),
        Some(b(RULE))
    );
    assert!(learn.moves(&e(MAYA), &variable(VAR)).unwrap().is_empty());
}
