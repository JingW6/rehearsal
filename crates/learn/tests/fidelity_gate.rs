//! The fidelity gate (package 3.5): what is shown about a person, decided by the test the
//! app runs first. Done when 1 to 4, and Builds 3, 4 and 5, on invented people whose
//! persona replies are stored and replayed through the gateway.

mod fidelity_support;

use std::sync::Arc;

use fidelity_support::*;
use kernel::nouns::Span;
use learn::fidelity::{Behavioural, Fidelity, Pass, Setup, Verdict, Waiting};
use serde::Serialize;

/// What a rehearsal would return about a person's behaviour: a simulated reply and the
/// stances of its samples.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Predictions {
    reply: String,
    stances: Vec<u8>,
}

fn predictions() -> Predictions {
    Predictions {
        reply: "Yes on the budget item, if I get one more day.".into(),
        stances: vec![5, 5, 4, 5],
    }
}

/// The payload as a screen, a command or a tool would send it.
fn payload<T: Serialize>(shown: &Behavioural<T>) -> String {
    serde_json::to_string(shown).unwrap()
}

fn withheld<T: Serialize>(shown: &Behavioural<T>) -> bool {
    let text = payload(shown);
    matches!(shown, Behavioural::Withheld { .. })
        && !text.contains("stances")
        && !text.contains("one more day")
        && !text.contains("predictions")
}

// ---------------------------------------------------------------------------
// Done when 1: one person with a planted signal and one without; predictions are shown
// for the first and hidden for the second.

#[test]
fn predictions_are_shown_for_the_planted_signal_and_hidden_for_the_other() {
    let people = [ann(340), cal(340)];
    let fx = Fixture::new(&people, &people, prompts("A"));
    let (_root, db) = folder("done-1");
    let f = Fidelity::open(&db).unwrap();
    let ticked = f.tick(&fx, t0()).unwrap();
    assert_eq!(ticked.claimed.len(), 2, "{ticked:?}");

    let setup = fx.current();
    let ann_gate = f.decide(&e("ann"), Some(&setup), t0()).unwrap();
    assert!(ann_gate.open, "{ann_gate:#?}");
    let cal_gate = f.decide(&e("cal"), Some(&setup), t0()).unwrap();
    assert!(!cal_gate.open, "{cal_gate:#?}");

    let shown = f
        .sample(&e("ann"), Some(&setup), t0(), |_| predictions())
        .unwrap();
    assert_eq!(
        shown,
        Behavioural::Shown {
            activation: ann_gate.activation.unwrap(),
            predictions: predictions(),
        }
    );
    assert!(payload(&shown).contains("one more day"));

    // Closed: nothing is sampled, and the payload holds no prediction.
    let mut sampled = false;
    let hidden = f
        .sample(&e("cal"), Some(&setup), t0(), |_| {
            sampled = true;
            predictions()
        })
        .unwrap();
    assert!(!sampled, "a closed gate is checked before sampling");
    assert!(withheld(&hidden), "{}", payload(&hidden));
}

// ---------------------------------------------------------------------------
// Done when 2: A → B → C → A during the cooldown, then a restart. At every step the gate
// stays closed: for a cached result, for a late A completion, and one second before day
// 30. There is no further holdout read. Then the same with the model.

/// The gate on Ann is closed, a turn cached while it was open is withheld, and a job run
/// reads nothing.
fn closed(
    f: &Fidelity,
    fx: &Fixture,
    cached: Option<&Pass>,
    reads: usize,
    at: kernel::nouns::Time,
) {
    let setup = fx.current();
    let gate = f.decide(&e("ann"), Some(&setup), at).unwrap();
    assert!(!gate.open, "at {at}: {gate:#?}");
    if let Some(pass) = cached {
        let again = f.release(pass, predictions(), Some(&setup), at).unwrap();
        assert!(withheld(&again), "at {at}: {}", payload(&again));
    }
    f.tick(fx, at).unwrap();
    assert_eq!(f.reads().unwrap().len(), reads, "at {at}: no further read");
    let gate = f.decide(&e("ann"), Some(&setup), at).unwrap();
    assert!(!gate.open, "at {at}, after the job ran: {gate:#?}");
}

/// The rest of the rollback, from the first change on: C, then A again, a restart, one
/// second before day 30, and day 30 itself on the same cases.
fn rest_of_rollback(
    root: &std::path::Path,
    db: Arc<store::Db>,
    fx: &Fixture,
    change: fn(&str) -> Setup,
    cached: Option<&Pass>,
) {
    let f = Fidelity::open(&db).unwrap();
    let reads = f.reads().unwrap().len();
    for (day, step) in [(2, "C"), (3, "A")] {
        fx.set(change(step));
        closed(&f, fx, cached, reads, t0().plus(days(day)));
    }
    // A, back again, is a new activation: an earlier pass under A does not count.
    let activations = f.activations().unwrap();
    assert_eq!(activations.len(), 4, "{activations:?}");
    assert_eq!(activations[3].setup, activations[0].setup);
    drop(db);

    let db = restart(root);
    let f = Fidelity::open(&db).unwrap();
    closed(&f, fx, cached, reads, t0().plus(days(3)).plus(Span(60)));

    let first = f.reads().unwrap()[0].at;
    let before = first.plus(days(30)).plus(Span(-1));
    closed(&f, fx, cached, reads, before);
    let status = f.status(&e("ann")).unwrap();
    assert_eq!(
        status.waiting,
        Some(Waiting::Cooldown {
            activation: 4,
            next: first.plus(days(30)),
        }),
        "{status:#?}"
    );

    // Day 30, on the same cases: the newest fifth is the one already read.
    closed(&f, fx, cached, reads, first.plus(days(30)));
    let status = f.status(&e("ann")).unwrap();
    assert!(
        matches!(status.waiting, Some(Waiting::FreshCases { .. })),
        "{status:#?}"
    );
    assert_eq!(
        fx.loads(),
        1,
        "the answers were loaded once, for the one check"
    );
}

/// Ann passes under A and a turn is cached; then B.
fn rollback_after_a_pass(change: fn(&str) -> Setup) {
    let people = [ann(340), cal(340)];
    let fx = Fixture::new(&people, &people, change("A"));
    let (root, db) = folder("rollback-pass");
    let f = Fidelity::open(&db).unwrap();
    f.tick(&fx, t0()).unwrap();
    let gate = f.decide(&e("ann"), Some(&fx.current()), t0()).unwrap();
    assert!(gate.open, "{gate:#?}");
    let pass = gate.pass().unwrap();
    let cached = f
        .release(&pass, predictions(), Some(&fx.current()), t0())
        .unwrap();
    assert!(matches!(cached, Behavioural::Shown { .. }));
    let reads = f.reads().unwrap().len();

    fx.set(change("B"));
    closed(&f, &fx, Some(&pass), reads, t0().plus(days(1)));
    rest_of_rollback(&root, db, &fx, change, Some(&pass));
}

/// The check under A is still running when B takes effect: its pass comes late.
fn rollback_with_a_late_completion(change: fn(&str) -> Setup) {
    let people = [ann(340), cal(340)];
    let fx = Fixture::new(&people, &people, change("A"));
    let (root, db) = folder("rollback-late");
    let (setup, db2) = (fx.setup.clone(), db.clone());
    fx.at_persona(move || {
        let b = change("B");
        *setup.lock().unwrap() = Some(b.clone());
        // Whoever asks the gate next notices the change.
        let f = Fidelity::open(&db2).unwrap();
        let gate = f.decide(&e("ann"), Some(&b), t0().plus(Span(60))).unwrap();
        assert!(!gate.open);
    });
    let f = Fidelity::open(&db).unwrap();
    f.tick(&fx, t0()).unwrap();

    let results = f.results(&e("ann")).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].verdict, Verdict::Passed, "{results:#?}");
    assert!(
        results[0].obsolete,
        "it completed for A after B took effect"
    );
    assert_eq!(results[0].activation, 1);
    let reads = f.reads().unwrap().len();
    closed(&f, &fx, None, reads, t0().plus(days(1)));
    rest_of_rollback(&root, db, &fx, change, None);
}

#[test]
fn a_prompt_rolled_back_during_the_cooldown_keeps_the_gate_closed() {
    rollback_after_a_pass(prompts);
}

#[test]
fn a_late_completion_for_a_rolled_back_prompt_keeps_the_gate_closed() {
    rollback_with_a_late_completion(prompts);
}

#[test]
fn a_model_rolled_back_during_the_cooldown_keeps_the_gate_closed() {
    rollback_after_a_pass(model);
}

#[test]
fn a_late_completion_for_a_rolled_back_model_keeps_the_gate_closed() {
    rollback_with_a_late_completion(model);
}

// ---------------------------------------------------------------------------
// Done when 3: 299 replies is listed as not tested, consumes no check and shows no
// behavioural prediction. At 300 the person becomes eligible.

#[test]
fn a_person_with_299_replies_is_not_tested_and_at_300_becomes_eligible() {
    let most = [ann(440), dee(300)];
    let fx = Fixture::new(&[ann(340), dee(299)], &most, prompts("A"));
    let (_root, db) = folder("done-3");
    let f = Fidelity::open(&db).unwrap();
    f.tick(&fx, t0()).unwrap();

    let status = f.status(&e("dee")).unwrap();
    assert_eq!(status.replies, 299);
    assert_eq!(status.verdict, Verdict::NotTestedYet);
    assert_eq!(
        status.waiting,
        Some(Waiting::MoreHistory {
            replies: 299,
            need: 300,
        })
    );
    let reads = f.reads().unwrap();
    assert!(
        reads.iter().all(|r| r.person.as_str() != "dee"),
        "{reads:?}"
    );
    assert_eq!(reads.len(), 1, "Ann's check, and none of Dee's");
    let mut sampled = false;
    let shown = f
        .sample(&e("dee"), Some(&fx.current()), t0(), |_| {
            sampled = true;
            predictions()
        })
        .unwrap();
    assert!(!sampled && withheld(&shown), "{}", payload(&shown));

    // The prompt changes, so Ann needs a pass again. The 300th reply comes in, and Ann's
    // newest fifth is new by then: both are checked in one batch, and the batch passes
    // the latest earlier read among them, Ann's.
    fx.set(prompts("B"));
    f.tick(&fx, t0().plus(days(1))).unwrap();
    assert_eq!(f.reads().unwrap().len(), 1);
    fx.import(&most);
    let at = t0().plus(days(31));
    let ticked = f.tick(&fx, at).unwrap();
    let dee_reads: Vec<_> = f
        .reads()
        .unwrap()
        .into_iter()
        .filter(|r| r.person.as_str() == "dee")
        .collect();
    assert_eq!(dee_reads.len(), 1, "{ticked:?}");
    assert_eq!(ticked.claimed.len(), 2, "{ticked:?}");
    for read in &ticked.claimed {
        assert_eq!(read.last_checked, Some(reads[0].at), "{read:?}");
    }
    let status = f.status(&e("dee")).unwrap();
    assert_eq!(status.replies, 300);
    assert_ne!(status.verdict, Verdict::NotTestedYet, "{status:#?}");
}

// ---------------------------------------------------------------------------
// Done when 4, and Build 3: model replies replay stored responses; the verdict and its
// numbers are stored per person and set-up, and passed, failed and not tested stay
// distinct.

#[test]
fn verdicts_and_numbers_are_kept_per_person_and_set_up_on_stored_replies() {
    let people = [ann(340), cal(340), dee(299)];
    let fx = Fixture::new(&people, &people, prompts("A"));
    let (_root, db) = folder("numbers");
    let f = Fidelity::open(&db).unwrap();
    f.tick(&fx, t0()).unwrap();
    assert!(
        fx.book.asked() > 0,
        "the persona was asked, and answered from the book"
    );

    let ann = f.status(&e("ann")).unwrap();
    assert_eq!(ann.verdict, Verdict::Passed);
    let result = ann.result.as_ref().unwrap();
    assert_eq!(result.setup, prompts("A"));
    let n = result.numbers.as_ref().unwrap();
    assert!(n.gain.low > 0.0 && n.gain.estimate >= 0.05, "{n:?}");
    assert!(n.gain.low <= n.gain.estimate && n.gain.estimate <= n.gain.high);
    assert!(n.spread.ratio >= 0.7 && n.spread.holds, "{n:?}");
    assert!(
        !n.swaps.is_empty() && n.swaps.iter().all(|s| s.worse),
        "{n:?}"
    );
    assert_eq!(n.failed, 0, "every persona call found its stored reply");

    let cal = f.status(&e("cal")).unwrap();
    assert_eq!(cal.verdict, Verdict::Failed);
    let result = cal.result.as_ref().unwrap();
    assert!(result.shortfalls.contains(&"gain".to_owned()), "{result:?}");
    assert!(result.numbers.is_some());

    let dee = f.status(&e("dee")).unwrap();
    assert_eq!(dee.verdict, Verdict::NotTestedYet);
    assert!(dee.result.is_none());

    // A new set-up: the verdicts are history, and each person is not tested yet under it.
    f.observe(&prompts("B"), t0().plus(days(1))).unwrap();
    for name in ["ann", "cal"] {
        let s = f.status(&e(name)).unwrap();
        assert_eq!(s.verdict, Verdict::NotTestedYet, "{s:#?}");
        assert_eq!(s.history.len(), 1);
        assert_eq!(s.history[0].setup, prompts("A"));
    }
}

// ---------------------------------------------------------------------------
// Build 5: one function decides. It is asked before sampling and again before a result
// is returned, cached turns, forks and links included; a set-up change closes it at once.

#[test]
fn a_set_up_change_closes_the_gate_before_any_job_runs() {
    let people = [ann(340), cal(340)];
    let fx = Fixture::new(&people, &people, prompts("A"));
    let (_root, db) = folder("closes");
    let f = Fidelity::open(&db).unwrap();
    f.tick(&fx, t0()).unwrap();

    // A rehearsal samples while the gate is open, and the prompt changes before the turn
    // is returned: the second check withholds it.
    let shown = f
        .sample(&e("ann"), Some(&prompts("A")), t0(), |_| {
            f.observe(&prompts("B"), t0().plus(Span(1))).unwrap();
            predictions()
        })
        .unwrap();
    assert!(withheld(&shown), "{}", payload(&shown));

    // A direct link to a turn of the earlier set-up, asked with no set-up at hand: the
    // gate reads the one in effect.
    let gate = f.decide(&e("ann"), None, t0().plus(Span(2))).unwrap();
    assert!(!gate.open);
    assert_eq!(gate.activation, Some(2));
}

#[test]
fn a_person_nobody_tested_and_a_folder_with_no_set_up_stay_closed() {
    let (_root, db) = folder("nobody");
    let f = Fidelity::open(&db).unwrap();
    let gate = f.decide(&e("ann"), None, t0()).unwrap();
    assert!(!gate.open);
    assert_eq!(f.status(&e("ann")).unwrap().waiting, Some(Waiting::NoSetup));
    let gate = f.decide(&e("ann"), Some(&prompts("A")), t0()).unwrap();
    assert!(!gate.open);
    assert!(gate.pass().is_none());
}
