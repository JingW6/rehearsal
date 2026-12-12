//! Refits, calibration, reference data and kinds (Builds 1, 9, 12, 14): weekly refits
//! and calibration refits each pass the backtest gate; a fitted model for an entity with
//! few observations starts from a prior pooled across entities of its kind; reference
//! data a pack ships is grounded as assumed, pinned, and replaced when your own history
//! beats it in a backtest; changing a kind re-runs the backtest of every behaviour that
//! reads it.

mod support;

use std::cell::RefCell;
use std::collections::BTreeMap;

use kernel::ledger::BehaviourKey;
use kernel::nouns::{BehaviourId, EventType, KindId, QuestionTemplateId, Time};
use kernel::schema::{Grounding, KindDef, Schema};
use learn::Verdict;
use learn::kinds::{Backtest, readers};
use learn::reference::Reference;
use learn::{Learn, LearnError};
use scoring::ledger::Ledger;
use support::*;

const FITTED: &str = "people/reply-fitted";
const START: &str = "2026-03-02T09:00:00Z";

fn fitted() -> Vec<BehaviourKey> {
    vec![key(FITTED, Grounding::Fitted, "base_rate")]
}

fn template() -> QuestionTemplateId {
    QuestionTemplateId::new(REPLY)
}

/// Whether a person replied on a day, by a fixed pattern: Maya on nine days in ten,
/// Odile on one in ten.
fn replies(who: &str, day: usize) -> bool {
    match who {
        MAYA => !day.is_multiple_of(10),
        ODILE => day.is_multiple_of(10),
        _ => day.is_multiple_of(2),
    }
}

#[test]
fn a_weekly_refit_is_kept_only_when_it_beats_what_is_in_force_on_the_next_twenty_percent() {
    let db = fast_folder("refit-gate");
    daily(
        &db,
        &[MAYA, ODILE],
        t(START),
        50,
        &fitted(),
        |_, _| 0.5,
        replies,
    );
    let now = t(START).plus(days(60));
    let learn = Learn::open(&db).unwrap();
    let first = learn.refit(&ledger(&db, now), now).unwrap();
    let v = first[0].verdict.clone().expect("enough to cut");
    // Each person's own rate beats the kind's base rate on the side that accepts.
    assert!(v.kept && v.candidate < v.current, "{v:?}");
    assert_eq!((v.tuned_on, v.accepted_on), (60, 20));
    let maya = learn
        .fit_in_force(&b(FITTED), &template(), &e(MAYA), now)
        .unwrap()
        .unwrap();
    let odile = learn
        .fit_in_force(&b(FITTED), &template(), &e(ODILE), now)
        .unwrap()
        .unwrap();
    assert!(maya.rate > 0.75 && odile.rate < 0.25, "{maya:?} {odile:?}");
    assert_eq!(maya.version, 1);

    // A week later nothing new has settled: the refit is no better than what is in force,
    // so it is not kept, and the fit in force is the same version.
    let later = now.plus(days(7));
    let second = learn.refit(&ledger(&db, later), later).unwrap();
    assert!(!second[0].verdict.as_ref().unwrap().kept);
    assert_eq!(
        learn
            .fit_in_force(&b(FITTED), &template(), &e(MAYA), later)
            .unwrap()
            .unwrap()
            .version,
        1
    );
    let gates = learn.gates(&format!("refit:{FITTED}:{REPLY}")).unwrap();
    assert_eq!(
        gates.iter().map(|(_, v)| v.kept).collect::<Vec<_>>(),
        [true, false]
    );
}

#[test]
fn a_fit_for_an_entity_with_few_observations_starts_from_the_prior_pooled_across_its_kind() {
    let db = fast_folder("refit-pooled");
    // Ike has one outcome, a "no", among the oldest; Maya and Odile have fifty each.
    daily(
        &db,
        &[IKE],
        t(START).plus(days(-1)),
        1,
        &fitted(),
        |_, _| 0.5,
        |_, _| false,
    );
    daily(
        &db,
        &[MAYA, ODILE],
        t(START),
        50,
        &fitted(),
        |_, _| 0.5,
        replies,
    );
    let now = t(START).plus(days(60));
    let learn = Learn::open(&db).unwrap();
    assert!(
        learn.refit(&ledger(&db, now), now).unwrap()[0]
            .verdict
            .as_ref()
            .unwrap()
            .kept
    );
    let fit = |who: &str| {
        learn
            .fit_in_force(&b(FITTED), &template(), &e(who), now)
            .unwrap()
            .unwrap()
    };
    let ike = fit(IKE);
    let w = learn.rules().prior_weight;
    // One "no" moves Ike a little off the pooled rate: (0 + w × pooled) ÷ (1 + w).
    assert_eq!(ike.n, 1);
    assert!(
        (ike.rate - w * ike.pooled / (1.0 + w)).abs() < 1e-12,
        "{ike:?}"
    );
    assert!(ike.rate > 0.4, "not his own rate of one outcome: {ike:?}");
    // Tomas has none: he starts at the pooled prior itself.
    let tomas = fit(TOMAS);
    assert_eq!((tomas.entity, tomas.rate), (None, ike.pooled));
}

#[test]
fn a_calibration_map_is_fitted_once_fifty_are_scored_and_kept_only_if_it_improves() {
    let db = fast_folder("calibration");
    // Overconfident: 0.9 or 0.1 is given, and what is given happens 6 times in 10.
    let p = |_: &str, day: usize| if day.is_multiple_of(2) { 0.9 } else { 0.1 };
    let found = |_: &str, day: usize| {
        if day.is_multiple_of(2) {
            day % 10 < 6
        } else {
            day % 10 >= 7
        }
    };
    let few = t(START).plus(days(70));
    daily(&db, &[MAYA], t(START), 70, &fitted(), p, found);
    let learn = Learn::open(&db).unwrap();
    // Seventy settled: 42 tune, fewer than 50. No map.
    assert!(
        learn
            .recalibrate(&ledger(&db, few), few)
            .unwrap()
            .is_empty()
    );

    daily(
        &db,
        &[MAYA],
        t(START).plus(days(70)),
        60,
        &fitted(),
        p,
        found,
    );
    let now = t(START).plus(days(131));
    let done = learn.recalibrate(&ledger(&db, now), now).unwrap();
    let (setup, v): &(String, Verdict) = &done[0];
    assert!(v.kept && v.candidate < v.current, "{v:?}");
    let map = learn.calibration_in_force(setup, now).unwrap().unwrap();
    assert_eq!((map.version, map.fitted_on), (1, 78));
    assert!(
        map.map.map(0.9) < 0.85,
        "pulled in from 0.9: {}",
        map.map.map(0.9)
    );

    // The same data again: no better than the map in force, not kept.
    let later = now.plus(days(7));
    let again = learn.recalibrate(&ledger(&db, later), later).unwrap();
    assert!(!again[0].1.kept);
    assert_eq!(
        learn
            .calibration_in_force(setup, later)
            .unwrap()
            .unwrap()
            .version,
        1
    );
}

fn table(rate: f64) -> Reference {
    Reference {
        name: "reply-rates".into(),
        origin: "an invented survey of office replies".into(),
        date: "2025-06".into(),
        population: "office workers, invented".into(),
        licence: "CC0".into(),
        rates: BTreeMap::from([("reply-in-a-day".to_owned(), rate)]),
    }
}

#[test]
fn reference_data_is_grounded_as_assumed_and_pinned() {
    let db = folder("reference-pin");
    let learn = Learn::open(&db).unwrap();
    let now = t(START);
    let mut unlicensed = table(0.9);
    unlicensed.licence = String::new();
    assert!(matches!(
        learn.ground("work", &unlicensed, now),
        Err(LearnError::Invalid(why)) if why.contains("licence")
    ));
    let first = learn.ground("work", &table(0.9), now).unwrap();
    let in_force = learn
        .in_force("work", "reply-rates", "reply-in-a-day", now)
        .unwrap()
        .unwrap();
    assert_eq!(
        (in_force.rate, in_force.grounding),
        (0.9, Grounding::Assumed)
    );
    // A new version from the pack is kept, not used, until you pin it.
    let second = learn.ground("work", &table(0.7), now).unwrap();
    assert_eq!(
        learn
            .in_force("work", "reply-rates", "reply-in-a-day", now)
            .unwrap()
            .unwrap()
            .hash,
        first
    );
    learn.repin("work", "reply-rates", &second).unwrap();
    assert_eq!(
        learn
            .in_force("work", "reply-rates", "reply-in-a-day", now)
            .unwrap()
            .unwrap()
            .rate,
        0.7
    );
}

#[test]
fn reference_data_is_replaced_when_your_own_history_beats_it_in_a_backtest() {
    // Your history matches the table: it stays.
    let db = fast_folder("reference-holds");
    let learn = Learn::open(&db).unwrap();
    learn.ground("work", &table(0.9), t(START)).unwrap();
    daily(&db, &[MAYA], t(START), 60, &[], |_, _| 0.5, replies);
    let now = t(START).plus(days(61));
    let v = learn
        .challenge(
            &ledger(&db, now),
            "work",
            "reply-rates",
            "reply-in-a-day",
            &template(),
            now,
        )
        .unwrap()
        .unwrap();
    assert!(!v.kept, "{v:?}");
    assert_eq!(
        learn
            .in_force("work", "reply-rates", "reply-in-a-day", now)
            .unwrap()
            .unwrap()
            .grounding,
        Grounding::Assumed
    );

    // Your history is far from it: your own rate replaces it, as fitted.
    let db = fast_folder("reference-beaten");
    let learn = Learn::open(&db).unwrap();
    learn.ground("work", &table(0.9), t(START)).unwrap();
    daily(&db, &[ODILE], t(START), 60, &[], |_, _| 0.5, replies);
    let v = learn
        .challenge(
            &ledger(&db, now),
            "work",
            "reply-rates",
            "reply-in-a-day",
            &template(),
            now,
        )
        .unwrap()
        .unwrap();
    assert!(v.kept && v.candidate < v.current, "{v:?}");
    let own = learn
        .in_force("work", "reply-rates", "reply-in-a-day", now)
        .unwrap()
        .unwrap();
    assert_eq!(own.grounding, Grounding::Fitted);
    assert!(own.rate < 0.3, "{own:?}");
    // The table itself is unchanged, and still pinned.
    assert_eq!(
        learn.pinned("work", "reply-rates").unwrap().unwrap().rates["reply-in-a-day"],
        0.9
    );
}

/// Records which behaviours it was asked to backtest.
#[derive(Default)]
struct Recorded(RefCell<Vec<BehaviourId>>);

impl Backtest for Recorded {
    fn run(
        &self,
        _: &Schema,
        behaviour: &BehaviourId,
        _: &Ledger,
        _: Time,
    ) -> learn::Result<Option<Verdict>> {
        self.0.borrow_mut().push(behaviour.clone());
        Ok(None)
    }
}

fn kind(id: &str, version: u32, events: &[&str]) -> KindDef {
    serde_json::from_value(serde_json::json!({
        "kind": id,
        "version": version,
        "events": events
            .iter()
            .map(|e| (e.to_string(), serde_json::json!({ "version": 1 })))
            .collect::<serde_json::Map<_, _>>(),
    }))
    .unwrap()
}

const TEAM: &str = "people/team";

fn kinds_schema(person_version: u32) -> Schema {
    let of = |id: &str, k: &str| {
        let mut d = behaviour(id, variable("x"), Grounding::Fitted, "base_rate");
        d.kind = KindId::new(k);
        d
    };
    let own = of("people/person-own", PERSON);
    let mut reads = of("people/team-reads-person", TEAM);
    reads.reads = vec![format!("{PERSON}.timezone")];
    let mut reacts = of("people/team-reacts-to-person", TEAM);
    reacts.on = vec![EventType::new("people/replied")];
    let apart = of("people/team-apart", TEAM);
    let mut s = schema(vec![own, reads, reacts, apart]);
    s.kinds.insert(
        KindId::new(PERSON),
        kind(PERSON, person_version, &["people/replied"]),
    );
    s.kinds.insert(KindId::new(TEAM), kind(TEAM, 1, &[]));
    s
}

#[test]
fn changing_a_kind_reruns_the_backtest_of_every_behaviour_that_reads_it() {
    let db = folder("kinds");
    let learn = Learn::open(&db).unwrap();
    let empty = Ledger::default();
    let readers_of_person = vec![
        b("people/person-own"),
        b("people/team-reacts-to-person"),
        b("people/team-reads-person"),
    ];
    assert_eq!(
        readers(&kinds_schema(1), &KindId::new(PERSON)),
        readers_of_person
    );

    // The first sight of a kind is not a change.
    let test = Recorded::default();
    assert!(
        learn
            .kinds_changed(&kinds_schema(1), &empty, &test, t(START))
            .unwrap()
            .is_empty()
    );
    assert!(test.0.borrow().is_empty());

    // The person kind changes: its three readers are backtested again, once.
    let reruns = learn
        .kinds_changed(&kinds_schema(2), &empty, &test, t(START).plus(days(1)))
        .unwrap();
    let mut tested = test.0.borrow().clone();
    tested.sort();
    assert_eq!(tested, readers_of_person);
    assert!(reruns.iter().all(|r| r.kind == KindId::new(PERSON)));
    assert!(
        learn
            .kinds_changed(&kinds_schema(2), &empty, &test, t(START).plus(days(2)))
            .unwrap()
            .is_empty()
    );
    assert_eq!(test.0.borrow().len(), 3);
    assert_eq!(
        learn.reruns(&b("people/team-reads-person")).unwrap().len(),
        1
    );
    assert!(learn.reruns(&b("people/team-apart")).unwrap().is_empty());
}
