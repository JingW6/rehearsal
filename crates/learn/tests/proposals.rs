//! Changes the app proposes and you decide (Builds 7, 8): one weekly proposal, to prompt
//! wording or card fields, never code, applied only when you approve it; and an assumed
//! value, changed only by you or by a proposal you accept, proposed after 3 misses in a
//! row.

mod support;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use kernel::ledger::{BehaviourKey, Forecast};
use kernel::nouns::{Span, Time, Value};
use kernel::questions::Distribution;
use kernel::schema::{Grounding, Schema};
use learn::assumed::By;
use learn::proposal::{
    ByGateway, Change, PromptReplay, PromptSet, Proposed, Proposer, State, Trace, proposal_prompt,
};
use learn::{Learn, LearnError};
use support::*;

const START: &str = "2026-03-02T09:00:00Z";
const PERSONA: &str = "people.persona";

fn base() -> PromptSet {
    PromptSet {
        prompts: BTreeMap::from([(
            PERSONA.to_owned(),
            "Reply as this person would, from their card.".to_owned(),
        )]),
        fields: vec!["situation".into(), "behaviour".into(), "count".into()],
    }
}

fn wording(text: &str) -> Change {
    Change::PromptWording {
        prompt: PERSONA.into(),
        instructions: text.into(),
    }
}

/// Proposes the changes given, one per call, and keeps what it was shown.
struct Script {
    changes: RefCell<Vec<Change>>,
    shown: RefCell<Vec<Vec<Trace>>>,
}

impl Script {
    fn new(changes: Vec<Change>) -> Script {
        Script {
            changes: RefCell::new(changes),
            shown: RefCell::default(),
        }
    }
}

impl Proposer for Script {
    fn propose(&self, _: &PromptSet, traces: &[Trace], _: u64) -> learn::Result<Proposed> {
        self.shown.borrow_mut().push(traces.to_vec());
        Ok(Proposed {
            change: self.changes.borrow_mut().remove(0),
            reason: "the misses were all replies that came after a reminder".into(),
        })
    }
}

/// Under wording that says "ask first", Maya's forecasts give "yes" 0.9; otherwise every
/// forecast gives an even chance.
struct Replay;

impl PromptReplay for Replay {
    fn replay(&self, set: &PromptSet, f: &Forecast) -> Result<Distribution, String> {
        let better = set.prompts[PERSONA].contains("ask first") && f.question.subject == e(MAYA);
        Ok(yes_no(if better { 0.9 } else { 0.5 }))
    }
}

/// Fifty days of questions for Maya and Odile. On the newest days (past the side that
/// tunes) the forecasts were sure of "yes" and wrong: the worst misses of all.
fn history(db: &store::Db) {
    daily(
        db,
        &[MAYA, ODILE],
        t(START),
        50,
        &[],
        |_, day| if day >= 40 { 0.99 } else { 0.5 },
        |who, day| day < 40 && (who == MAYA) != (day % 10 == 0),
    );
}

fn now() -> Time {
    t(START).plus(days(60))
}

#[test]
fn one_proposal_a_week_applied_only_when_you_approve_it() {
    let db = fast_folder("proposal-weekly");
    history(&db);
    let learn = Learn::open(&db).unwrap();
    let proposer = Script::new(vec![
        wording("Reply as this person would, from their card; ask first."),
        wording("Reply in one line."),
    ]);
    let l = ledger(&db, now());
    let p = learn
        .propose_weekly(&l, &base(), &proposer, &Replay, now())
        .unwrap()
        .expect("the week's proposal");
    assert_eq!(p.state, State::Proposed, "it passed the gate: {p:?}");
    assert!(p.candidate < p.current);
    // The traces came from the side that tunes, and name no one.
    let shown = proposer.shown.borrow()[0].clone();
    assert!(!shown.is_empty() && shown.len() <= 12);
    for trace in &shown {
        assert_ne!(
            trace.committed,
            yes_no(0.99),
            "a trace from past the tuning cut"
        );
        assert!(!trace.text().contains("person/"), "{}", trace.text());
    }
    // Not applied until you approve it.
    assert_eq!(learn.prompt_set(&base(), now()).unwrap(), (0, base()));
    // One a week: the same week makes no second proposal, and the model is not asked.
    let later = now().plus(days(2));
    assert_eq!(
        learn
            .propose_weekly(&ledger(&db, later), &base(), &proposer, &Replay, later)
            .unwrap(),
        None
    );
    assert_eq!(proposer.shown.borrow().len(), 1);

    assert_eq!(learn.approve(&p.id, &base(), later).unwrap(), 1);
    let (version, set) = learn.prompt_set(&base(), later).unwrap();
    assert_eq!(version, 1);
    assert!(set.prompts[PERSONA].contains("ask first"));
    assert_ne!(set.id(), base().id(), "a new prompt set");
    assert!(matches!(
        learn.approve(&p.id, &base(), later),
        Err(LearnError::Refused(_))
    ));

    // Next week's proposal does no better on the side that accepts: it is rejected, and
    // cannot be applied.
    let next = now().plus(days(7));
    let q = learn
        .propose_weekly(&ledger(&db, next), &base(), &proposer, &Replay, next)
        .unwrap()
        .unwrap();
    assert_eq!(q.state, State::Rejected);
    assert!(matches!(
        learn.approve(&q.id, &base(), next),
        Err(LearnError::Refused(_))
    ));
    assert_eq!(learn.prompt_set(&base(), next).unwrap().0, 1);
}

#[test]
fn a_change_is_to_prompt_wording_or_card_fields_and_never_to_code() {
    // A reply can name only the two kinds of change.
    let code =
        r#"{"change":{"to":"code","path":"crates/learn/src/lib.rs","patch":"-"},"reason":"r"}"#;
    assert!(serde_json::from_str::<Proposed>(code).is_err());
    let schema = serde_json::to_string(&schemars::schema_for!(Proposed)).unwrap();
    assert!(schema.contains("prompt_wording") && schema.contains("card_fields"));
    assert!(!schema.contains("\"code\""));

    // Within them: only a prompt in the set, only a field a card row has.
    let set = base();
    assert!(matches!(
        set.with(&Change::PromptWording {
            prompt: "learn.propose".into(),
            instructions: "Propose anything.".into()
        }),
        Err(LearnError::Refused(_))
    ));
    assert!(matches!(
        set.with(&Change::CardFields {
            fields: vec!["situation".into(), "salary".into()]
        }),
        Err(LearnError::Refused(why)) if why.contains("salary")
    ));
    let fields = set
        .with(&Change::CardFields {
            fields: vec!["situation".into(), "behaviour".into(), "confidence".into()],
        })
        .unwrap();
    assert_eq!(fields.fields[2], "confidence");

    // A change that does not fit is the week's proposal, rejected.
    let db = fast_folder("proposal-refused");
    history(&db);
    let learn = Learn::open(&db).unwrap();
    let proposer = Script::new(vec![Change::CardFields {
        fields: vec!["salary".into()],
    }]);
    let p = learn
        .propose_weekly(&ledger(&db, now()), &base(), &proposer, &Replay, now())
        .unwrap()
        .unwrap();
    assert_eq!(p.state, State::Rejected);
    assert!(p.reason.contains("refused"), "{}", p.reason);
}

#[test]
fn the_proposal_is_asked_through_the_gateway_with_its_traces_held_to_the_work_data_rule() {
    let reply = r#"{"change":{"to":"prompt_wording","prompt":"people.persona","instructions":"Reply as this person would; ask first."},"reason":"replies follow a question"}"#;

    // An endpoint approved for work data: the strong model is asked once, and the
    // traces travel as records, naming no one.
    let db = Arc::new(fast_folder("proposal-gateway"));
    history(&db);
    let model = Fixed::new(reply);
    let gw = gateway(db.clone(), model.clone(), true, vec![proposal_prompt()]);
    let learn = Learn::open(&db).unwrap();
    let p = learn
        .propose_weekly(
            &ledger(&db, now()),
            &base(),
            &ByGateway(&gw),
            &Replay,
            now(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(p.state, State::Proposed);
    assert_eq!(p.change, wording("Reply as this person would; ask first."));
    let calls = model.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].model, "strong-model");
    assert!(
        calls[0]
            .prompt
            .contains("trace 1: template people/reply-v1")
    );
    assert!(!calls[0].prompt.contains("person/"));

    // An endpoint not approved for work data: the traces are not sent, and no proposal
    // is kept for the week.
    let db = Arc::new(fast_folder("proposal-not-approved"));
    history(&db);
    let model = Fixed::new(reply);
    let gw = gateway(db.clone(), model.clone(), false, vec![proposal_prompt()]);
    let learn = Learn::open(&db).unwrap();
    let refused = learn.propose_weekly(
        &ledger(&db, now()),
        &base(),
        &ByGateway(&gw),
        &Replay,
        now(),
    );
    assert!(matches!(refused, Err(LearnError::Model(_))), "{refused:?}");
    assert!(model.calls().is_empty());
    assert!(learn.weekly_proposals().unwrap().is_empty());
}

// ---------------------------------------------------------------------------
// Assumed values

const GUESS: &str = "people/delay-assumed";
const FIT: &str = "people/delay-fitted";

fn assumed_schema() -> Schema {
    let mut guess = behaviour(
        GUESS,
        variable("delay"),
        Grounding::Assumed,
        "assumed_delay",
    );
    guess.assumed = Some(assumed_range(2.0, 4.0, 8.0));
    schema(vec![
        guess,
        behaviour(FIT, variable("delay"), Grounding::Fitted, "base_rate"),
    ])
}

fn under() -> Vec<BehaviourKey> {
    vec![key(GUESS, Grounding::Assumed, "assumed_delay")]
}

/// A delay forecast about Maya under the assumed range, found to be `hours`.
fn delay(db: &store::Db, at: Time, hours_: f64) {
    let f = forecast(
        DELAY,
        MAYA,
        at.plus(Span(-1)),
        at,
        range(2.0, 4.0, 8.0),
        under(),
    );
    append(db, at, settled(&f, Value::Number(hours_), at, &[]));
}

#[test]
fn an_assumed_value_changes_only_when_you_change_it_or_accept_a_proposal() {
    let db = folder("assumed");
    let s = assumed_schema();
    let learn = Learn::open(&db).unwrap();
    let at = |d: i64| t(START).plus(days(d));
    let value = |when: Time| {
        learn
            .assumed(&s, &b(GUESS), &e(MAYA), when)
            .unwrap()
            .unwrap()
    };
    let check = |when: Time| learn.check_misses(&s, &ledger(&db, when), when).unwrap();
    assert_eq!(
        (value(at(0)).by, value(at(0)).range),
        (By::Pack, assumed_range(2.0, 4.0, 8.0))
    );

    // A hit, two misses, a hit, two misses: never three in a row.
    for (d, h) in [
        (1, 3.0),
        (2, 12.0),
        (3, 14.0),
        (4, 5.0),
        (5, 15.0),
        (6, 16.0),
    ] {
        delay(&db, at(d), h);
        assert!(check(at(d)).is_empty(), "day {d}");
    }
    // A third miss in a row: a proposal, around what happened.
    delay(&db, at(7), 20.0);
    let made = check(at(7));
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].misses.len(), 3);
    let suggested = made[0].suggested.clone().unwrap();
    assert_eq!(
        (suggested.low, suggested.best, suggested.high),
        (2.0, 16.0, 20.0)
    );
    // Proposed is not changed: the pack's value stands. A fourth miss makes no second
    // proposal: the misses are counted again from this one.
    assert_eq!(value(at(7)).by, By::Pack);
    delay(&db, at(8), 21.0);
    assert!(check(at(8)).is_empty());

    // You accept it: the value changes, to what it suggested.
    assert_eq!(learn.accept_assumed(&made[0].id, at(9)).unwrap(), 1);
    let accepted = value(at(9));
    assert_eq!(
        (accepted.by, accepted.version, accepted.range),
        (By::Proposal, 1, suggested)
    );
    // You change it yourself.
    learn
        .set_assumed(
            &s,
            &b(GUESS),
            &e(MAYA),
            &assumed_range(4.0, 10.0, 24.0),
            at(10),
        )
        .unwrap();
    assert_eq!((value(at(10)).by, value(at(10)).version), (By::You, 2));
    // Only an assumed behaviour has an assumed value to change.
    assert!(matches!(
        learn.set_assumed(&s, &b(FIT), &e(MAYA), &assumed_range(1.0, 2.0, 3.0), at(10)),
        Err(LearnError::Refused(_))
    ));
}

#[test]
fn a_declined_proposal_leaves_the_value_and_three_new_misses_are_needed_for_another() {
    let db = folder("assumed-declined");
    let s = assumed_schema();
    let learn = Learn::open(&db).unwrap();
    let at = |d: i64| t(START).plus(days(d));
    let check = |when: Time| learn.check_misses(&s, &ledger(&db, when), when).unwrap();
    for d in 1..=3 {
        delay(&db, at(d), 30.0);
    }
    let made = check(at(3));
    learn.decline_assumed(&made[0].id, at(4)).unwrap();
    assert_eq!(
        learn
            .assumed(&s, &b(GUESS), &e(MAYA), at(4))
            .unwrap()
            .unwrap()
            .by,
        By::Pack
    );
    for d in 5..=6 {
        delay(&db, at(d), 30.0);
        assert!(check(at(d)).is_empty(), "day {d}");
    }
    delay(&db, at(7), 30.0);
    assert_eq!(check(at(7)).len(), 1);
}
