//! The five "Done when" sentences of package 1.3, each against a stub endpoint over real
//! HTTP and a real data folder.

mod support;

use std::collections::BTreeSet;
use std::sync::{Arc, Barrier};
use std::thread;

use gateway::{
    Content, Dialect, Failure, FirstWording, Kind, Money, Outcome, Refusal, Request, Rule,
};
use support::*;

// ---------------------------------------------------------------------------
// 1. Under concurrent calls against a stub endpoint the budget is never exceeded and the
//    first stored response wins. [Budget] (The property test is tests/budget_spec.rs.)

/// Eight threads at once against a stub that answers each request with a new text, slowly,
/// and a budget that pays for three calls. Every call settles at what it reserved.
fn eight_at_once(
    same_key: bool,
    flaws: &[FirstWording],
) -> (
    Vec<Result<gateway::Answer<Said>, Refusal>>,
    Stub,
    gateway::Gateway,
) {
    let stub = Stub::start(|_, n| {
        wait();
        hosted_reply(&said(&format!("reply {n}")), "end_turn", 100)
    });
    let mut settings = one_endpoint(&stub.url);
    let main = settings.endpoints.get_mut("main").unwrap();
    for model in main.models.values() {
        main.prices.insert(model.clone(), per_mtok(0.0, 10.0));
    }
    // 100 output tokens at $10 a million is $0.001 a call.
    settings.budget = 0.003;
    let gateway = Arc::new(open(&fresh("concurrent"), settings).first_worded(flaws));
    let start = Arc::new(Barrier::new(8));
    let answers: Vec<_> = (0..8)
        .map(|i| {
            let (gateway, start) = (gateway.clone(), start.clone());
            thread::spawn(move || {
                let seed = if same_key { 1 } else { i };
                let request =
                    Request::new("persona", seed).with(Content::own("What will Ines say?"));
                start.wait();
                gateway.call::<Said>(&request)
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|t| t.join().unwrap())
        .collect();
    let gateway = Arc::try_unwrap(gateway).ok().unwrap();
    (answers, stub, gateway)
}

#[test]
fn concurrent_calls_never_exceed_the_budget() {
    let (answers, stub, gateway) = eight_at_once(false, &[]);
    let limit = Money::from_dollars(0.003);
    assert!(
        gateway.committed() <= limit,
        "spent {} of {}",
        gateway.committed(),
        limit
    );
    assert!(
        stub.count() <= 3,
        "{} calls paid for by a budget of three",
        stub.count()
    );
    let paid = answers.iter().filter(|a| a.is_ok()).count();
    let refused = answers
        .iter()
        .filter(|a| matches!(a, Err(Refusal::NeedsBudget { .. })))
        .count();
    assert_eq!(paid, stub.count());
    assert_eq!(
        paid + refused,
        8,
        "every call is paid for or refused: {answers:?}"
    );
}

#[test]
fn concurrent_calls_for_one_key_all_use_the_first_stored_response() {
    let (answers, stub, gateway) = eight_at_once(true, &[]);
    assert!(stub.count() <= 3);
    let used: BTreeSet<String> = answers
        .iter()
        .filter_map(|a| match a.as_ref().ok()?.outcome {
            Outcome::Value(ref v) => Some(v.says.clone()),
            Outcome::Failed(_) => None,
        })
        .collect();
    let key = answers
        .iter()
        .find_map(|a| a.as_ref().ok())
        .unwrap()
        .key
        .clone();
    let stored: Said = serde_json::from_str(&gateway.cached(&key).unwrap().unwrap()).unwrap();
    assert_eq!(
        used,
        BTreeSet::from([stored.says]),
        "every call used the stored response"
    );
}

#[test]
fn checking_then_spending_overspends_under_concurrent_calls() {
    // The first wording: check the budget, call, and count the cost when the reply comes.
    let (_, stub, gateway) = eight_at_once(false, &[FirstWording::CheckThenSpend]);
    assert!(
        gateway.committed() > Money::from_dollars(0.003) && stub.count() > 3,
        "the first wording should overspend here; it made {} calls",
        stub.count()
    );
}

// ---------------------------------------------------------------------------
// 2. Replaying a finished run makes no network call.

#[test]
fn replaying_a_finished_run_makes_no_network_call() {
    // One call fails twice: the stub cuts off any reply about the broken boiler.
    let stub = Stub::start(|hit, _| {
        if hit.body.contains("boiler") {
            hosted_reply(&said("the boiler"), "max_tokens", 100)
        } else {
            hosted_reply(&said("fine"), "end_turn", 10)
        }
    });
    let db = fresh("replay");
    let run = [
        Request::new("persona", 1).with(Content::own("Ask about the quote.")),
        Request::new("persona", 2).with(Content::own("Ask about the quote.")),
        Request::new("persona", 3).with(Content::own("Ask about the boiler.")),
        Request::new("card", 1).with(Content::own("Notes for the card.")),
    ];
    let first: Vec<_> = {
        let gateway = open(&db, one_endpoint(&stub.url));
        run.iter()
            .map(|r| gateway.call::<Said>(r).unwrap())
            .collect()
    };
    assert!(matches!(first[2].outcome, Outcome::Failed(_)));
    let calls = stub.count();
    assert_eq!(calls, 5, "three calls, and the failed one tried twice");

    // Later, after a restart: the same data folder, a new gateway.
    let gateway = open(&db, one_endpoint(&stub.url));
    let again: Vec<_> = run
        .iter()
        .map(|r| gateway.replay::<Said>(r).unwrap())
        .collect();
    assert_eq!(stub.count(), calls, "a replay made a network call");
    for (a, b) in first.iter().zip(&again) {
        assert_eq!(a.key, b.key);
        match (&a.outcome, &b.outcome) {
            (Outcome::Value(x), Outcome::Value(y)) => assert_eq!(x, y),
            (Outcome::Failed(_), Outcome::Failed(_)) => {}
            other => panic!("the replay read something else: {other:?}"),
        }
    }
}

// ---------------------------------------------------------------------------
// 3. A truncated or schema-invalid reply is counted as failed, never parsed.

fn failed_reply(dialect: Dialect, reply: Answer) -> (Vec<Failure>, Stub, gateway::Gateway, String) {
    let stub = {
        let reply = reply.clone();
        Stub::start(move |_, _| reply.clone())
    };
    let mut settings = one_endpoint(&stub.url);
    settings.endpoints.get_mut("main").unwrap().dialect = dialect;
    let gateway = open(&fresh("failed"), settings);
    let answer = gateway
        .call::<Said>(&Request::new("persona", 1).with(Content::own("Say something.")))
        .unwrap();
    let Outcome::Failed(why) = answer.outcome else {
        panic!("{reply:?} was parsed: {:?}", answer.outcome);
    };
    (why, stub, gateway, answer.key)
}

/// A reply from the stub, and the failure it must be counted as.
type Case = (Dialect, Answer, fn(&Failure) -> bool);

#[test]
fn a_truncated_or_schema_invalid_reply_is_failed_and_never_parsed() {
    let cases: Vec<Case> = vec![
        // Cut off, though the text happens to be valid JSON.
        (
            Dialect::Hosted,
            hosted_reply(&said("cut"), "max_tokens", 100),
            |f| matches!(f, Failure::Unfinished(r) if r == "max_tokens"),
        ),
        (
            Dialect::Local,
            local_reply(&said("cut"), "length"),
            |f| matches!(f, Failure::Unfinished(r) if r == "length"),
        ),
        (
            Dialect::Hosted,
            hosted_reply(&said("no"), "refusal", 1),
            |f| matches!(f, Failure::Unfinished(r) if r == "refusal"),
        ),
        // The wrong type.
        (
            Dialect::Hosted,
            hosted_reply(r#"{"says": 5}"#, "end_turn", 5),
            |f| matches!(f, Failure::Schema(_)),
        ),
        (
            Dialect::Hosted,
            hosted_reply(r#"{"said": "hi"}"#, "end_turn", 5),
            |f| matches!(f, Failure::Schema(_)),
        ),
        // JSON in a fence, and JSON with more after it: not repaired.
        (
            Dialect::Hosted,
            hosted_reply(&format!("```json\n{}\n```", said("hi")), "end_turn", 5),
            |f| matches!(f, Failure::NotJson(_)),
        ),
        (
            Dialect::Local,
            local_reply(&format!("{} and more", said("hi")), "stop"),
            |f| matches!(f, Failure::NotJson(_)),
        ),
    ];
    for (dialect, reply, expected) in cases {
        let (why, stub, gateway, key) = failed_reply(dialect, reply.clone());
        assert_eq!(why.len(), 2, "tried once more on the same seed: {why:?}");
        assert!(why.iter().all(expected), "{reply:?} failed as {why:?}");
        assert_eq!(stub.count(), 2);
        assert_eq!(
            gateway.cached(&key).unwrap(),
            None,
            "a failed reply was stored"
        );
    }
}

// ---------------------------------------------------------------------------
// 4. A prompt that contains work-restricted text is refused for an endpoint that is not
//    approved for it.

#[test]
fn work_text_is_refused_for_an_endpoint_not_approved_for_it() {
    let cloud = Stub::start(|_, _| hosted_reply(&said("from the cloud"), "end_turn", 5));
    let here = Stub::start(|_, _| local_reply(&said("from here"), "stop"));
    let mut settings = one_endpoint(&cloud.url);
    settings
        .endpoints
        .get_mut("main")
        .unwrap()
        .approved_for_work = false;
    let mut approved = endpoint(Dialect::Local, &here.url);
    approved.approved_for_work = true;
    settings.endpoints.insert("here".into(), approved);
    settings
        .sources
        .insert(sid("family-chat"), source(false, None));
    settings
        .sources
        .insert(sid("work-mail"), source(true, None));
    let gateway = open(&fresh("work"), settings);

    let personal = Content::record(sid("family-chat"), "m-1", "Dinner at seven?");
    let work = Content::record(sid("work-mail"), "m-2", "The Atlas launch moves to May.");

    // Personal text alone goes to the personal endpoint.
    let ok = gateway
        .call::<Said>(&Request::new("persona", 1).with(personal.clone()).on("main"))
        .unwrap();
    assert_eq!(ok.label.rule(), Rule::Personal);
    assert_eq!(cloud.count(), 1);

    // One work record makes the whole prompt work data: refused there, before any call.
    let mixed = Request::new("persona", 1)
        .with(personal.clone())
        .with(work.clone());
    let refused = gateway.call::<Said>(&mixed.clone().on("main")).unwrap_err();
    assert!(
        matches!(&refused, Refusal::NotApproved { endpoint, rule: Rule::Work } if endpoint == "main"),
        "{refused:?}"
    );
    assert_eq!(cloud.count(), 1);

    // With no endpoint named, it goes to the approved one.
    let answer = gateway.call::<Said>(&mixed).unwrap();
    assert_eq!(answer.endpoint, "here");
    assert_eq!(answer.label.rule(), Rule::Work);
    assert_eq!(here.count(), 1);

    // Text derived from it inherits the rule.
    let Outcome::Value(derived) = answer.outcome else {
        panic!()
    };
    let from_derived = Request::new("card", 1)
        .with(Content::derived(derived.says, &answer.label))
        .on("main");
    assert!(matches!(
        gateway.call::<Said>(&from_derived),
        Err(Refusal::NotApproved {
            rule: Rule::Work,
            ..
        })
    ));
    assert_eq!(
        cloud.count(),
        1,
        "derived work text reached an endpoint not approved for it"
    );
}

// ---------------------------------------------------------------------------
// 5. A persona call that names a tool is refused before any network call.

#[test]
fn a_persona_or_extraction_call_that_names_a_tool_is_refused_before_any_call() {
    let stub = Stub::start(|_, _| hosted_reply(&said("hello"), "end_turn", 5));
    let gateway = open(&fresh("tools"), one_endpoint(&stub.url));
    for (prompt, kind) in [("persona", Kind::Persona), ("extract", Kind::Extraction)] {
        let request = Request::new(prompt, 1)
            .with(Content::own("Hello."))
            .tool("send_email");
        let refused = gateway.call::<Said>(&request).unwrap_err();
        assert!(
            matches!(&refused, Refusal::Tools { kind: k, tools, .. } if *k == kind && tools == &["send_email"]),
            "{refused:?}"
        );
    }
    assert_eq!(stub.count(), 0, "a call with tools reached the endpoint");
    let log = gateway.log().unwrap();
    assert_eq!(log.len(), 2);
    assert!(
        log.iter().all(|row| row.outcome == "refused: tools"),
        "{log:?}"
    );

    // The same calls without tools go through.
    gateway
        .call::<Said>(&Request::new("persona", 1).with(Content::own("Hello.")))
        .unwrap();
    assert_eq!(stub.count(), 1);
}
