//! Done when 3: every form gives the same output for the same seed, and fails validation
//! if it reads something it did not declare. With them, what each form computes, and the
//! declarations it checks: what it emits, what a choice may set, its grounding.

use std::collections::BTreeMap;

use forms::fitted::{regression_params, timing_params};
use kernel::api::Behaviour;
use kernel::engine::{Attr, Rng, View};
use kernel::nouns::{EntityId, Event, EventType, Input, Time, Value};
use kernel::schema::{AssumedRange, BehaviourDef, Grounding, Target};
use stats::logistic::{Logistic, sigmoid};
use stats::survival::{Timing, Wait};

fn t(s: &str) -> Time {
    Time::parse(s).unwrap()
}

/// A Monday.
const AT: &str = "2026-03-02T09:00:00Z";

fn def(
    form: &str,
    grounding: Grounding,
    governs: Target,
    reads: &[&str],
    emits: &[&str],
    params: &[(&str, Value)],
) -> BehaviourDef {
    BehaviourDef {
        behaviour: format!("_t/{form}-v1").as_str().into(),
        kind: "_t/thing".into(),
        about: String::new(),
        governs,
        form: form.into(),
        form_version: "1".into(),
        grounding,
        on: vec!["_t/ask".into()],
        reads: reads.iter().map(|r| (*r).to_owned()).collect(),
        emits: emits.iter().map(|e| EventType::new(*e)).collect(),
        settable: Vec::new(),
        params: params
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
        assumed: None,
        backtest: (grounding == Grounding::Fitted).then(|| "fixtures".into()),
        active: true,
    }
}

fn n(v: f64) -> Value {
    Value::Number(v)
}

fn s(v: &str) -> Value {
    Value::Text(v.into())
}

fn event(e: &str) -> Target {
    Target::Event(EventType::new(e))
}

fn view(attributes: &[(&str, f64)]) -> View {
    View {
        entity: EntityId::new("thing-1"),
        kind: "_t/thing".into(),
        as_of: t(AT),
        events: Vec::new(),
        attributes: attributes
            .iter()
            .map(|(k, v)| {
                let attr = Attr {
                    value: Some(Value::Number(*v)),
                    grounding: Grounding::Assumed,
                };
                ((*k).to_owned(), attr)
            })
            .collect(),
        related: BTreeMap::new(),
        beliefs: Vec::new(),
    }
}

fn trigger(fields: &[(&str, f64)]) -> Event {
    let fields = fields
        .iter()
        .map(|(k, v)| ((*k).to_owned(), n(*v)))
        .collect();
    Event::draft("_t/ask", t(AT), vec![EntityId::new("thing-1")], fields)
}

/// One case per form: a definition that reads `reads_one` and a view where it is known.
struct Case {
    def: BehaviourDef,
    view: View,
    trigger: Event,
    reads_one: &'static str,
}

fn cases() -> Vec<Case> {
    let mut stated = def(
        "stated_range",
        Grounding::Assumed,
        event("_t/done"),
        &["typical_days"],
        &["_t/done"],
        &[
            ("chance", n(0.9)),
            ("delay", s("typical_days")),
            ("unit", s("days")),
        ],
    );
    stated.assumed = Some(AssumedRange {
        param: "delay".into(),
        low: 1.0,
        best: 3.0,
        high: 8.0,
        sure: 0.8,
    });
    let attrs = view(&[
        ("level", 30.0),
        ("capacity", 60.0),
        ("notice_days", 10.0),
        ("use_per_day", 4.0),
        ("rate", 0.4),
        ("reply", 0.6),
        ("load", 2.0),
        ("typical_days", 3.0),
    ]);
    let case = |def, reads_one| Case {
        def,
        view: attrs.clone(),
        trigger: trigger(&[("litres", 50.0), ("units", 100.0)]),
        reads_one,
    };
    vec![
        case(
            def(
                "arithmetic",
                Grounding::Rule,
                Target::Variable("level".into()),
                &["level", "capacity"],
                &["_t/level"],
                &[
                    ("op", s("add")),
                    ("amount", s("trigger.litres")),
                    ("cap", s("capacity")),
                    ("emit", s("_t/level")),
                    ("field", s("litres")),
                ],
            ),
            "capacity",
        ),
        case(
            def(
                "schedule",
                Grounding::Rule,
                event("_t/due"),
                &["notice_days"],
                &["_t/due"],
                &[("after", s("notice_days")), ("unit", s("days"))],
            ),
            "notice_days",
        ),
        case(
            def(
                "stock_flow",
                Grounding::Rule,
                event("_t/empty"),
                &["use_per_day"],
                &["_t/empty"],
                &[
                    ("stock", s("trigger.units")),
                    ("outflow", s("use_per_day")),
                    ("unit", s("days")),
                ],
            ),
            "use_per_day",
        ),
        case(
            def(
                "base_rate",
                Grounding::Fitted,
                event("_t/ack"),
                &["rate"],
                &["_t/ack"],
                &[("rate", s("rate"))],
            ),
            "rate",
        ),
        case(
            def(
                "timing",
                Grounding::Fitted,
                event("_t/reply"),
                &["reply"],
                &["_t/reply"],
                &[
                    ("reply", s("reply")),
                    ("q0", n(0.5)),
                    ("q10", n(1.0)),
                    ("q25", n(2.0)),
                    ("q50", n(4.0)),
                    ("q75", n(9.0)),
                    ("q90", n(20.0)),
                    ("q100", n(46.0)),
                    ("unit", s("hours")),
                ],
            ),
            "reply",
        ),
        case(
            def(
                "regression",
                Grounding::Fitted,
                event("_t/yes"),
                &["load"],
                &["_t/yes"],
                &[("intercept", n(0.3)), ("coef.load", n(-0.5))],
            ),
            "load",
        ),
        case(stated, "typical_days"),
    ]
}

fn build(def: &BehaviourDef) -> Result<Box<dyn Behaviour>, String> {
    forms::all().build(def, &def.params)
}

fn refused(def: &BehaviourDef) -> String {
    match build(def) {
        Ok(_) => panic!("{} built", def.form),
        Err(e) => e,
    }
}

fn react(b: &dyn Behaviour, case: &Case, seed: u64) -> Vec<Event> {
    b.react(&case.view, &case.trigger, &mut Rng::new(seed, 0))
}

#[test]
fn there_is_one_case_for_every_shipped_form() {
    let mut forms: Vec<String> = cases().into_iter().map(|c| c.def.form).collect();
    forms.sort();
    let mut shipped: Vec<&str> = forms::shipped().iter().map(|(s, _)| s.form).collect();
    shipped.sort();
    assert_eq!(forms, shipped);
}

#[test]
fn every_form_gives_the_same_output_for_the_same_seed() {
    for case in cases() {
        let a = build(&case.def).unwrap();
        let b = build(&case.def).unwrap();
        let outputs: Vec<Vec<Event>> = (0..300)
            .map(|seed| react(a.as_ref(), &case, seed))
            .collect();
        for (seed, out) in outputs.iter().enumerate() {
            assert_eq!(
                *out,
                react(b.as_ref(), &case, seed as u64),
                "{} at seed {seed}",
                case.def.form
            );
            assert_eq!(
                *out,
                react(a.as_ref(), &case, seed as u64),
                "{} again at seed {seed}",
                case.def.form
            );
        }
        assert!(
            outputs.iter().any(|o| !o.is_empty()),
            "{} never acted",
            case.def.form
        );
        // Rules are exact; the others draw from the seed, so seeds differ.
        let mut seen: Vec<&Vec<Event>> = Vec::new();
        for o in &outputs {
            if !seen.contains(&o) {
                seen.push(o);
            }
        }
        let distinct = seen.len();
        if case.def.grounding == Grounding::Rule {
            assert_eq!(
                distinct, 1,
                "{} is a rule and should not vary",
                case.def.form
            );
        } else {
            assert!(distinct >= 2, "{} does not use the seed", case.def.form);
        }
    }
}

#[test]
fn every_form_fails_validation_if_it_reads_what_it_did_not_declare() {
    for case in cases() {
        assert!(
            build(&case.def).is_ok(),
            "{} builds as declared",
            case.def.form
        );
        let mut undeclared = case.def.clone();
        undeclared.reads.retain(|r| r != case.reads_one);
        let err = refused(&undeclared);
        assert!(
            err.contains(&format!("reads `{}`", case.reads_one)),
            "{}: {err}",
            case.def.form
        );
    }
}

#[test]
fn a_form_reads_only_its_own_kind() {
    let mut d = cases().remove(3).def; // base rate
    d.params.insert("rate".into(), s("other/kind.rate"));
    d.reads.push("other/kind.rate".into());
    assert!(refused(&d).contains("own kind"));
}

#[test]
fn every_form_refuses_an_event_it_does_not_declare_it_emits() {
    for case in cases() {
        let mut d = case.def.clone();
        d.emits.clear();
        let err = refused(&d);
        assert!(err.contains("not in its `emits`"), "{}: {err}", d.form);
    }
}

#[test]
fn every_form_refuses_an_input_a_choice_may_not_set() {
    for case in cases() {
        let spec = forms::shipped()
            .into_iter()
            .find(|(s, _)| s.form == case.def.form)
            .unwrap()
            .0;
        let allowed: Vec<&str> = spec.settable().collect();
        let not_allowed = case
            .def
            .params
            .keys()
            .find(|k| !allowed.contains(&k.as_str()))
            .unwrap();
        let mut d = case.def.clone();
        d.settable = vec![Input::new(not_allowed.as_str())];
        let err = refused(&d);
        assert!(err.contains("a choice may not set"), "{}: {err}", d.form);
        if let Some(ok) = allowed.iter().find(|a| case.def.params.contains_key(**a)) {
            d.settable = vec![Input::new(*ok)];
            assert!(build(&d).is_ok(), "{} lets a choice set {ok}", d.form);
        }
    }
    // Fitted numbers come from the record: a choice sets none of them.
    for (spec, _) in forms::shipped()
        .iter()
        .filter(|(s, _)| s.grounding == Grounding::Fitted)
    {
        assert_eq!(spec.settable().count(), 0, "{}", spec.form);
    }
}

#[test]
fn every_form_refuses_another_grounding_version_or_parameter() {
    for case in cases() {
        let mut d = case.def.clone();
        d.grounding = if d.grounding == Grounding::Rule {
            Grounding::Fitted
        } else {
            Grounding::Rule
        };
        assert!(refused(&d).contains("grounded as"), "{}", d.form);

        let mut d = case.def.clone();
        d.form_version = "2".into();
        assert!(
            refused(&d).contains("version 2 is not available"),
            "{}",
            d.form
        );

        let mut d = case.def.clone();
        d.params.insert("colour".into(), s("blue"));
        assert!(
            refused(&d).contains("`colour` is not a parameter"),
            "{}",
            d.form
        );
    }
}

#[test]
fn a_declaration_says_what_a_form_reads_emits_and_lets_a_choice_set() {
    let mut d = cases().remove(0).def;
    d.settable = vec![Input::new("amount")];
    let decl = forms::declaration(&d, &d.params).unwrap();
    assert_eq!(
        decl.reads.iter().map(String::as_str).collect::<Vec<_>>(),
        ["capacity", "level"]
    );
    assert_eq!(
        decl.emits.iter().map(EventType::as_str).collect::<Vec<_>>(),
        ["_t/level"]
    );
    assert_eq!(
        decl.settable.iter().map(Input::as_str).collect::<Vec<_>>(),
        ["amount"]
    );
}

// ---------------------------------------------------------------------------
// What each form computes

fn only(events: Vec<Event>) -> Event {
    assert_eq!(events.len(), 1, "{events:?}");
    events.into_iter().next().unwrap()
}

#[test]
fn arithmetic_adds_up_to_the_cap_and_is_silent_on_an_unknown_input() {
    let case = cases().remove(0);
    let b = build(&case.def).unwrap();
    let out = only(react(b.as_ref(), &case, 0));
    assert_eq!(
        (out.kind.as_str(), out.at, out.number("litres")),
        ("_t/level", t(AT), Some(60.0))
    );

    let mut d = case.def.clone();
    d.params.insert("op".into(), s("subtract"));
    d.params.insert("floor".into(), n(0.0));
    assert_eq!(
        only(react(build(&d).unwrap().as_ref(), &case, 0)).number("litres"),
        Some(0.0)
    );

    let unknown = Case {
        view: view(&[("capacity", 60.0)]),
        ..case
    };
    assert!(
        react(b.as_ref(), &unknown, 0).is_empty(),
        "the level is unknown"
    );
}

#[test]
fn schedule_counts_plain_days_or_working_days() {
    let case = cases().remove(1);
    let out = only(react(build(&case.def).unwrap().as_ref(), &case, 0));
    assert_eq!(out.at, t("2026-03-12T09:00:00Z"));

    let mut d = case.def.clone();
    d.params.insert("working".into(), Value::Bool(true));
    let friday = Case {
        trigger: Event {
            at: t("2026-03-06T09:00:00Z"),
            ..case.trigger.clone()
        },
        ..case
    };
    // Ten working days after a Friday is the Friday two weeks on.
    assert_eq!(
        only(react(build(&d).unwrap().as_ref(), &friday, 0)).at,
        t("2026-03-20T09:00:00Z")
    );
    assert_eq!(
        forms::rule::working_days_after(t("2026-03-06T09:00:00Z"), 1),
        t("2026-03-09T09:00:00Z")
    );

    d.params.insert("unit".into(), s("hours"));
    assert!(refused(&d).contains("working time is counted in days"));
}

#[test]
fn stock_and_flow_finds_when_the_stock_reaches_its_threshold() {
    let case = cases().remove(2);
    let b = build(&case.def).unwrap();
    // 100 units at 4 a day run out in 25 days.
    assert_eq!(
        only(react(b.as_ref(), &case, 0)).at,
        t("2026-03-27T09:00:00Z")
    );

    let mut d = case.def.clone();
    d.params.insert("inflow".into(), n(5.0));
    assert!(
        react(build(&d).unwrap().as_ref(), &case, 0).is_empty(),
        "a growing stock never runs out"
    );

    let at_zero = Case {
        trigger: trigger(&[("units", 0.0)]),
        ..case
    };
    assert_eq!(
        only(react(b.as_ref(), &at_zero, 0)).at,
        t(AT),
        "an empty stock is empty now"
    );
}

fn share_acting(b: &dyn Behaviour, case: &Case, seeds: u64) -> f64 {
    (0..seeds)
        .filter(|s| !react(b, case, *s).is_empty())
        .count() as f64
        / seeds as f64
}

#[test]
fn base_rate_acts_at_its_rate() {
    let case = cases().remove(3);
    let share = share_acting(build(&case.def).unwrap().as_ref(), &case, 4_000);
    assert!((share - 0.4).abs() < 0.025, "{share}");
}

#[test]
fn timing_replies_at_its_rate_with_delays_from_its_fit() {
    // A fit from waits: half reply, at 1 to 10 hours; the rest are silent to 48 hours.
    let waits: Vec<Wait> = (0..200)
        .map(|i| match i % 2 {
            0 => Wait {
                duration: 1.0 + (i / 2) as f64 * 9.0 / 99.0,
                observed: true,
            },
            _ => Wait {
                duration: 48.0,
                observed: false,
            },
        })
        .collect();
    let fit = Timing::fit(&waits, 24.0).unwrap();
    let mut d = cases().remove(4).def;
    d.params = timing_params(&fit, "hours");
    d.reads.clear();
    let case = Case {
        def: d,
        view: view(&[]),
        trigger: trigger(&[]),
        reads_one: "",
    };
    let b = build(&case.def).unwrap();
    let mut delays: Vec<f64> = (0..4_000)
        .filter_map(|s| {
            react(b.as_ref(), &case, s)
                .first()
                .map(|e| e.at.since(t(AT)).0 as f64 / 3_600.0)
        })
        .collect();
    let share = delays.len() as f64 / 4_000.0;
    assert!(
        (share - fit.reply).abs() < 0.025,
        "{share} against {}",
        fit.reply
    );
    delays.sort_by(f64::total_cmp);
    for (level, knot) in [
        (0.25, fit.knots[2]),
        (0.5, fit.knots[3]),
        (0.75, fit.knots[4]),
    ] {
        let got = kernel::questions::quantile(&delays, level);
        assert!(
            (got - knot).abs() < 0.3,
            "delay at {level}: {got} against {knot}"
        );
    }
    assert!(delays.first().unwrap() >= &fit.knots[0] && delays.last().unwrap() <= &fit.knots[6]);
}

#[test]
fn regression_acts_at_the_fitted_probability() {
    let fit = Logistic {
        intercept: 0.3,
        coefs: vec![-0.5],
    };
    let mut d = cases().remove(5).def;
    d.params = regression_params(&fit, &["load"]);
    let case = Case {
        def: d,
        view: view(&[("load", 2.0)]),
        trigger: trigger(&[]),
        reads_one: "load",
    };
    let share = share_acting(build(&case.def).unwrap().as_ref(), &case, 4_000);
    let want = sigmoid(0.3 - 0.5 * 2.0);
    assert_eq!(want, fit.probability(&[2.0]));
    assert!((share - want).abs() < 0.025, "{share} against {want}");
    let unknown = Case {
        view: view(&[]),
        ..case
    };
    assert!(react(build(&unknown.def).unwrap().as_ref(), &unknown, 0).is_empty());
}

#[test]
fn a_stated_range_is_held_wider_than_stated() {
    let case = cases().remove(6);
    let b = build(&case.def).unwrap();
    let mut delays: Vec<f64> = (0..8_000)
        .filter_map(|s| {
            react(b.as_ref(), &case, s)
                .first()
                .map(|e| e.at.since(t(AT)).0 as f64 / 86_400.0)
        })
        .collect();
    let acted = delays.len() as f64 / 8_000.0;
    assert!(
        (acted - 0.9).abs() < 0.02,
        "it happens at its chance: {acted}"
    );
    let inside =
        delays.iter().filter(|d| (1.0..=8.0).contains(*d)).count() as f64 / delays.len() as f64;
    // Stated 80% sure; held as 68.1% (§04 "From assumed to scored").
    assert!((inside - 0.681).abs() < 0.02, "{inside}");
    delays.sort_by(f64::total_cmp);
    let median = kernel::questions::quantile(&delays, 0.5);
    assert!(
        (median - 3.0).abs() < 0.1,
        "the best guess is the median: {median}"
    );

    // A choice that sets the delay moves the centre, and keeps the spread.
    let mut set = case.def.clone();
    set.params.insert("delay".into(), n(6.0));
    let moved = build(&set).unwrap();
    let mut later: Vec<f64> = (0..8_000)
        .filter_map(|s| {
            react(moved.as_ref(), &case, s)
                .first()
                .map(|e| e.at.since(t(AT)).0 as f64 / 86_400.0)
        })
        .collect();
    later.sort_by(f64::total_cmp);
    assert!((kernel::questions::quantile(&later, 0.5) - 6.0).abs() < 0.1);
}

#[test]
fn a_stated_range_needs_its_range() {
    let mut d = cases().remove(6).def;
    d.assumed = None;
    assert!(refused(&d).contains("`assumed`"));
    let mut d = cases().remove(6).def;
    d.assumed.as_mut().unwrap().param = "colour".into();
    assert!(refused(&d).contains("chance, delay or value"));
}
