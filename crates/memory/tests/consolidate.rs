//! Consolidation, forgetting by expiry, rebuild and compare, and the jobs (Builds 9, 10,
//! 15, 17; done when 6): consolidation runs in the background, nightly, when accumulated
//! importance passes a threshold or after a large miss, never per message; it proposes
//! small delta edits to card text, each with its reason, and applies none. A rebuilt card
//! that differs is flagged, and the live card is unchanged.

mod support;

use std::sync::Arc;

use kernel::nouns::BeliefState;
use memory::{Edit, Memory, Trigger};
use schedule::{Jobs, Scheduler, Stage, cadence};
use store::Db;
use support::*;

fn notes(db: &Db, importance: f64, from: &str, n: usize) {
    let memory = Memory::open(db).unwrap();
    for i in 0..n {
        let at = t(from).plus(hours(i as i64));
        let ep = episode(
            &format!("ep-{from}-{i}"),
            &format!("t{i}"),
            &[MAYA],
            vec![line(&format!("{from}-{i}"), at, MAYA, "Noted, thanks.")],
            importance,
        );
        memory.store_episode(&ep, at).unwrap();
    }
}

#[test]
fn consolidation_is_due_nightly_on_accumulated_importance_or_after_a_large_miss_never_per_message()
{
    let db = folder("due");
    let memory = Memory::open(&db).unwrap();
    let start = t("2026-11-01T02:00:00Z");
    memory.consolidate(start).unwrap();
    assert_eq!(memory.due(start.plus(hours(1))).unwrap(), None);

    // Messages arrive; none consolidates, and below the threshold none makes it due.
    notes(&db, 0.4, "2026-11-01T09:00:00Z", 5);
    assert!(
        memory.proposals(&e(MAYA)).unwrap().is_empty(),
        "never per message"
    );
    assert_eq!(memory.due(t("2026-11-01T15:00:00Z")).unwrap(), None);
    // Accumulated importance passes the threshold.
    notes(&db, 0.9, "2026-11-01T16:00:00Z", 4);
    assert!(matches!(
        memory.due(t("2026-11-01T20:00:00Z")).unwrap(),
        Some(Trigger::Importance(_))
    ));
    memory.consolidate(t("2026-11-01T20:00:00Z")).unwrap();
    assert_eq!(memory.due(t("2026-11-01T21:00:00Z")).unwrap(), None);

    // A large miss makes it due at once.
    let b = memory
        .propose(
            &claim(MAYA, "a date is at risk", "asks for a written plan"),
            &[r("2026-11-01T09:00:00Z-0")],
            t("2026-11-01T21:00:00Z"),
        )
        .unwrap();
    memory
        .step(
            &b,
            &outcome(
                "2026-11-01T09:00:00Z-1",
                "t1",
                t("2026-11-01T10:00:00Z"),
                0.0,
                0.95,
            ),
            t("2026-11-01T22:00:00Z"),
        )
        .unwrap();
    assert_eq!(
        memory.due(t("2026-11-01T22:30:00Z")).unwrap(),
        Some(Trigger::LargeMiss)
    );
    memory.consolidate(t("2026-11-01T23:00:00Z")).unwrap();

    // And a night after the last run, whatever happened.
    assert_eq!(memory.due(t("2026-11-02T22:00:00Z")).unwrap(), None);
    assert_eq!(
        memory.due(t("2026-11-02T23:00:00Z")).unwrap(),
        Some(Trigger::Nightly)
    );
}

#[test]
fn consolidation_proposes_small_delta_edits_with_reasons_and_applies_none() {
    let db = folder("proposals");
    let memory = Memory::open(&db).unwrap();
    notes(&db, 0.5, "2026-10-01T09:00:00Z", 4);
    let rec = |i: usize| format!("2026-10-01T09:00:00Z-{i}");
    let keep = memory
        .propose(
            &claim(
                MAYA,
                "a date is at risk",
                "asks for a written plan the same day",
            ),
            &[r(&rec(0))],
            t("2026-10-02T09:00:00Z"),
        )
        .unwrap();
    let drop = memory
        .state(
            &claim(MAYA, "it is Friday", "replies about three times slower"),
            t("2026-10-02T09:00:00Z"),
        )
        .unwrap();
    for i in 0..3 {
        memory
            .step(
                &keep,
                &outcome(
                    &rec(i),
                    &format!("t{i}"),
                    t("2026-10-01T09:00:00Z"),
                    1.0,
                    0.5,
                ),
                t("2026-10-03T09:00:00Z"),
            )
            .unwrap();
    }
    assert_eq!(
        memory.belief(&keep).unwrap().unwrap().belief.state,
        BeliefState::Active
    );
    // The live card holds the Friday row, which you then contradict.
    let rows = memory.rows_of(&e(MAYA), t("2026-10-03T09:00:00Z")).unwrap();
    assert_eq!(rows.len(), 2);
    let friday = rows.iter().find(|r| r.belief == drop).unwrap().clone();
    memory
        .write_card(
            &e(MAYA),
            vec![friday],
            "first card",
            t("2026-10-03T10:00:00Z"),
        )
        .unwrap();
    memory.contradict(&drop, t("2026-10-04T09:00:00Z")).unwrap();

    let done = memory.consolidate(t("2026-10-05T02:00:00Z")).unwrap();
    assert_eq!(done.proposed, 2);
    let proposals = memory.proposals(&e(MAYA)).unwrap();
    assert_eq!(proposals.len(), 2);
    // One row added, one removed: each a delta on version 1, with its reason.
    assert!(
        proposals
            .iter()
            .all(|p| p.base == 1 && !p.reason.is_empty())
    );
    assert!(
        proposals
            .iter()
            .any(|p| matches!(&p.edit, Edit::Add(row) if row.belief == keep))
    );
    assert!(proposals.iter().any(
        |p| matches!(&p.edit, Edit::Remove { belief } if *belief == drop)
            && p.reason.contains("you contradicted it")
    ));
    // Nothing was applied: the live card is still version 1, as written.
    let live = memory
        .card(&e(MAYA), t("2026-10-06T00:00:00Z"))
        .unwrap()
        .unwrap();
    assert_eq!(live.version, 1);
    assert_eq!(live.rows.len(), 1);
    // A second run proposes the same edits no second time.
    assert_eq!(
        memory
            .consolidate(t("2026-10-06T02:00:00Z"))
            .unwrap()
            .proposed,
        0
    );
    assert_eq!(memory.proposals(&e(MAYA)).unwrap().len(), 2);
}

#[test]
fn consolidation_expires_candidates_after_60_days() {
    let db = folder("expire");
    let memory = Memory::open(&db).unwrap();
    notes(&db, 0.5, "2026-09-01T09:00:00Z", 1);
    let b = memory
        .propose(
            &claim(MAYA, "lunch comes up", "suggests a new place"),
            &[r("2026-09-01T09:00:00Z-0")],
            t("2026-09-01T10:00:00Z"),
        )
        .unwrap();
    assert_eq!(
        memory
            .consolidate(t("2026-10-30T02:00:00Z"))
            .unwrap()
            .expired,
        0
    );
    assert_eq!(
        memory
            .consolidate(t("2026-10-31T02:00:00Z"))
            .unwrap()
            .expired,
        1
    );
    assert_eq!(
        memory.belief(&b).unwrap().unwrap().belief.state,
        BeliefState::Closed
    );
}

#[test]
fn a_rebuilt_card_that_differs_is_flagged_and_the_live_card_is_unchanged() {
    let db = Arc::new(folder("rebuild"));
    let gateway = gateway(db.clone(), Stored::from_fixture("maya"));
    let memory = Memory::open(&db).unwrap();
    let ep = |id: &str, th: &str, at: &str| {
        episode(
            &format!("ep-{id}"),
            th,
            &[MAYA],
            vec![line(id, t(at), MAYA, "Plan in writing, today.")],
            0.5,
        )
    };
    memory
        .write(
            &gateway,
            &ep("w1", "t1", "2026-11-03T09:00:00Z"),
            t("2026-11-03T10:00:00Z"),
        )
        .unwrap();
    memory
        .write(
            &gateway,
            &ep("w3", "t2", "2026-11-10T09:00:00Z"),
            t("2026-11-10T10:00:00Z"),
        )
        .unwrap();
    let b = memory.beliefs(&e(MAYA), t("2026-11-10T10:00:00Z")).unwrap()[0]
        .belief
        .id
        .clone();
    memory
        .step(
            &b,
            &outcome("w1", "t1", t("2026-11-03T09:00:00Z"), 1.0, 0.4),
            t("2026-11-11T09:00:00Z"),
        )
        .unwrap();

    // A card written from the beliefs as they are rebuilds the same: nothing is flagged.
    let rows = memory.rows_of(&e(MAYA), t("2026-11-11T09:00:00Z")).unwrap();
    memory
        .write_card(
            &e(MAYA),
            rows.clone(),
            "from beliefs",
            t("2026-11-11T10:00:00Z"),
        )
        .unwrap();
    let same = memory.rebuild(&e(MAYA), t("2026-11-12T02:00:00Z")).unwrap();
    assert!(same.differences.is_empty(), "{:?}", same.differences);
    assert!(!same.flagged);

    // An edited card, a row's confidence moved by hand, differs from the rebuild.
    let mut edited = rows.clone();
    edited[0].confidence = 0.95;
    memory
        .write_card(
            &e(MAYA),
            edited,
            "edited by hand",
            t("2026-11-13T10:00:00Z"),
        )
        .unwrap();
    let before = memory.cards(&e(MAYA)).unwrap();
    let rebuilt = memory.rebuild(&e(MAYA), t("2026-11-14T02:00:00Z")).unwrap();
    assert!(rebuilt.flagged);
    assert_eq!(rebuilt.live_version, Some(2));
    assert_eq!(rebuilt.differences.len(), 1, "{:?}", rebuilt.differences);
    assert!(
        rebuilt.differences[0].contains("confidence 0.95 on the card, 0.56 rebuilt"),
        "{:?}",
        rebuilt.differences
    );
    // Flagged, not applied: the live card and its versions are as they were.
    assert_eq!(memory.cards(&e(MAYA)).unwrap(), before);
    let flags = memory.flags(&e(MAYA)).unwrap();
    assert_eq!(flags.len(), 1);
    assert_eq!(flags[0].live_version, Some(2));
}

#[test]
fn the_consolidate_and_rebuild_jobs_are_registered_on_the_scheduler_and_run() {
    let module = memory::job::module();
    let jobs = Jobs::new(vec![schedule::snapshot::module(), module]).unwrap();
    let consolidate = jobs.get("consolidate").expect("registered");
    assert_eq!(consolidate.stage, Stage::Consolidate);
    assert_eq!(
        consolidate.every,
        cadence::EVERY_30_MINUTES,
        "checked often, run when due"
    );
    let rebuild = jobs.get("rebuild-cards").expect("registered");
    assert_eq!(rebuild.every, cadence::MONTHLY);
    assert_eq!(jobs.module_of("consolidate"), Some("memory"));

    // Run by the scheduler on a real data folder: the consolidate job expires a stale
    // candidate; the rebuild job flags an edited card.
    let db = folder("jobs");
    let memory = Memory::open(&db).unwrap();
    notes(&db, 0.5, "2026-09-01T09:00:00Z", 1);
    let b = memory
        .propose(
            &claim(MAYA, "lunch comes up", "suggests a new place"),
            &[r("2026-09-01T09:00:00Z-0")],
            t("2026-09-01T10:00:00Z"),
        )
        .unwrap();
    let mut rows = memory.rows_of(&e(MAYA), t("2026-09-01T10:00:00Z")).unwrap();
    rows[0].confidence = 0.9;
    memory
        .write_card(&e(MAYA), rows, "edited by hand", t("2026-09-01T11:00:00Z"))
        .unwrap();

    let now = t("2026-11-15T00:00:00Z");
    let scheduler = Scheduler::new(jobs);
    scheduler.start(&db, now).unwrap();
    let ran = scheduler.run_due(&db, now).unwrap();
    assert!(
        ran.iter().all(|r| matches!(r, schedule::Ran::Done { .. })),
        "{ran:?}"
    );
    assert_eq!(
        memory.belief(&b).unwrap().unwrap().belief.state,
        BeliefState::Closed
    );
    assert_eq!(memory.flags(&e(MAYA)).unwrap().len(), 1);
}
