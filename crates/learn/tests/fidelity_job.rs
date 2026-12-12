//! The fidelity test run as a job (package 3.5): who is tested, when a person's newest
//! fifth may be read, the claim on each read, and progress on the job table. Done when 5,
//! and Builds 1, 2, 6, 7, 8 and 9, on invented people whose persona replies are stored.

mod fidelity_support;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Barrier, OnceLock};
use std::thread;

use evals::split::Split;
use fidelity_support::*;
use kernel::nouns::Span;
use learn::fidelity::job::{self, Wire};
use learn::fidelity::{Fidelity, Inputs, Verdict, Waiting};
use schedule::{JobTable, Jobs, Ran, Scheduler, Stage, cadence};
use store::Db;

fn reads_of(f: &Fidelity, name: &str) -> usize {
    f.reads()
        .unwrap()
        .iter()
        .filter(|r| r.person.as_str() == name)
        .count()
}

// ---------------------------------------------------------------------------
// Done when 5: on day 30, unchanged or overlapping cases still wait. With a fresh newest
// fifth, two workers race and exactly one checks the current set-up; only its pass opens
// the gate.

#[test]
fn on_day_30_overlapping_cases_wait_and_of_two_racing_workers_one_checks() {
    let most = [ann(440), cal(340)];
    let fx = Fixture::new(&[ann(340), cal(340)], &most, prompts("A"));
    let (_root, db) = folder("race");
    let f = Fidelity::open(&db).unwrap();
    f.tick(&fx, t0()).unwrap();
    assert_eq!(f.reads().unwrap().len(), 2);
    let first = f.reads().unwrap()[0].clone();

    // Ann needs a pass again under B.
    fx.set(prompts("B"));
    f.tick(&fx, t0().plus(days(1))).unwrap();
    let day30 = first.at.plus(days(30));

    // Day 30 on the same cases, then on an import too small to clear the cases read.
    f.tick(&fx, day30).unwrap();
    assert_eq!(f.reads().unwrap().len(), 2);
    fx.import(&[ann(380), cal(340)]);
    f.tick(&fx, day30).unwrap();
    assert_eq!(f.reads().unwrap().len(), 2);
    let status = f.status(&e("ann")).unwrap();
    assert_eq!(
        status.waiting,
        Some(Waiting::FreshCases {
            activation: 2,
            after: first.last_stimulus,
        }),
        "{status:#?}"
    );
    assert_eq!(
        fx.loads(),
        1,
        "no answer is loaded while the dates say wait"
    );

    // A fresh newest fifth: two workers, each past the dates, race for the claim.
    let ann_dates: Vec<_> = world(&most)
        .dates()
        .into_iter()
        .filter(|d| d.person.as_str() == "ann")
        .collect();
    let fresh = Split::new(ann_dates).unwrap();
    assert!(fresh.check_from() > first.last_stimulus);
    let workers: Vec<Fixture> = (0..2)
        .map(|_| Fixture::new(&most, &most, prompts("B")))
        .collect();
    let barrier = Arc::new(Barrier::new(2));
    for w in &workers {
        let b = barrier.clone();
        w.at_card(move || {
            b.wait();
        });
    }
    let ticked: Vec<_> = thread::scope(|s| {
        let handles: Vec<_> = workers
            .iter()
            .map(|w| {
                let db = db.clone();
                s.spawn(move || Fidelity::open(&db).unwrap().tick(w, day30).unwrap())
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let claimed: Vec<_> = ticked.iter().flat_map(|t| t.claimed.clone()).collect();
    assert_eq!(claimed.len(), 1, "{ticked:#?}");
    let read = &claimed[0];
    assert_eq!(read.person.as_str(), "ann");
    assert_eq!(read.activation, 2, "it checks the set-up in effect");
    assert_eq!(read.last_checked, Some(first.at));
    assert_eq!(reads_of(&f, "ann"), 2);
    assert_eq!(reads_of(&f, "cal"), 1, "Cal's cases did not change");
    assert_eq!(
        workers.iter().map(Fixture::loads).sum::<usize>(),
        1,
        "only the worker that claimed loads answers"
    );

    let gate = f.decide(&e("ann"), Some(&prompts("B")), day30).unwrap();
    assert!(gate.open, "{gate:#?}");
    let status = f.status(&e("ann")).unwrap();
    assert_eq!(status.result.as_ref().unwrap().read, read.n);
}

#[test]
fn a_read_cut_short_by_a_restart_is_spent() {
    let people = [ann(340), cal(340)];
    let fx = Fixture::new(&people, &people, prompts("A"));
    let (root, db) = folder("interrupt");
    fx.at_persona(|| panic!("the server stops"));
    let crashed = catch_unwind(AssertUnwindSafe(|| {
        Fidelity::open(&db).unwrap().tick(&fx, t0()).unwrap();
    }));
    assert!(crashed.is_err());
    {
        let f = Fidelity::open(&db).unwrap();
        assert_eq!(f.reads().unwrap().len(), 2, "both reads were claimed");
        assert!(f.results(&e("ann")).unwrap().is_empty());
    }
    drop(db);

    let db = restart(&root);
    let f = Fidelity::open(&db).unwrap();
    f.tick(&fx, t0().plus(Span(3_600))).unwrap();
    assert_eq!(
        f.reads().unwrap().len(),
        2,
        "the restart reads nothing again"
    );
    assert_eq!(fx.loads(), 1);
    let results = f.results(&e("ann")).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].verdict, Verdict::Interrupted, "{results:#?}");
    let gate = f
        .decide(&e("ann"), Some(&fx.current()), t0().plus(Span(3_600)))
        .unwrap();
    assert!(!gate.open);
    let status = f.status(&e("ann")).unwrap();
    assert_eq!(status.verdict, Verdict::NotTestedYet);
    assert_eq!(
        status.waiting,
        Some(Waiting::Cooldown {
            activation: 1,
            next: t0().plus(days(30)),
        })
    );
    // The run set on the job table ended: its seeds failed, and it is not queued.
    assert!(JobTable::new(&db).queue().unwrap().is_empty());

    // Day 30, same cases: still nothing to read.
    f.tick(&fx, t0().plus(days(30))).unwrap();
    assert_eq!(f.reads().unwrap().len(), 2);
}

// ---------------------------------------------------------------------------
// Build 1: after an import the test is queued for each person still needing a pass; each
// model or prompt change, a rollback included, queues a fresh one at once; pending jobs
// coalesce per person; queueing reads nothing.

#[test]
fn every_change_queues_a_fresh_test_and_pending_tests_coalesce() {
    let people = [ann(340), cal(340)];
    let fx = Fixture::new(&people, &people, prompts("A"));
    let (_root, db) = folder("queue");
    let f = Fidelity::open(&db).unwrap();
    f.tick(&fx, t0()).unwrap();
    assert!(
        f.pending()
            .unwrap()
            .iter()
            .all(|p| p.person.as_str() != "ann")
    );

    for (day, p) in [(1, "B"), (2, "C"), (3, "A")] {
        let act = f.observe(&prompts(p), t0().plus(days(day))).unwrap();
        let pending = f.pending().unwrap();
        let mut who: Vec<&str> = pending.iter().map(|p| p.person.as_str()).collect();
        who.sort();
        assert_eq!(who, ["ann", "cal"], "one pending test each: {pending:#?}");
        assert!(
            pending.iter().all(|p| p.activation == act.n),
            "{pending:#?}"
        );
    }
    fx.set(prompts("A"));
    f.tick(&fx, t0().plus(days(3))).unwrap();
    assert_eq!(f.reads().unwrap().len(), 2, "queueing grants no read");
    assert_eq!(f.activations().unwrap().len(), 4);
}

// ---------------------------------------------------------------------------
// Build 2: the five people you exchange most messages with are tested first, each with
// 300 replies or more.

#[test]
fn the_five_you_exchange_most_messages_with_are_tested_first() {
    // Replies far enough apart that the messages exchanged keep the same order.
    let people = [
        someone("pia", 290),
        someone("quin", 240),
        someone("rae", 190),
        someone("sol", 140),
        someone("tor", 90),
        someone("uma", 40),
    ];
    let fx = Fixture::new(&people, &people, prompts("A"));
    let (_root, db) = folder("who-first");
    let f = Fidelity::open(&db).unwrap();
    f.tick(&fx, t0()).unwrap();
    for (rank, who) in people[..5].iter().enumerate() {
        let s = f.status(&e(who.name)).unwrap();
        assert_eq!(s.rank, Some(rank + 1), "{s:#?}");
        assert_eq!(
            s.waiting,
            Some(Waiting::MoreHistory {
                replies: who.replies,
                need: 300,
            })
        );
    }
    let uma = f.status(&e("uma")).unwrap();
    assert_eq!(uma.rank, None);
    assert_eq!(uma.waiting, Some(Waiting::NotAmongFirst));
    assert!(
        f.pending()
            .unwrap()
            .iter()
            .all(|p| p.person.as_str() != "uma")
    );
    assert!(f.reads().unwrap().is_empty());
    assert_eq!(fx.loads(), 0);
}

// ---------------------------------------------------------------------------
// Build 6: the job reports progress on the job table.

#[test]
fn a_check_reports_progress_on_the_job_table() {
    let people = [ann(340), cal(340)];
    let fx = Fixture::new(&people, &people, prompts("A"));
    let (_root, db) = folder("progress");
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (db2, seen2) = (db.clone(), seen.clone());
    fx.at_persona(move || {
        *seen2.lock().unwrap() = JobTable::new(&db2).queue().unwrap();
    });
    let f = Fidelity::open(&db).unwrap();
    f.tick(&fx, t0()).unwrap();

    let during = seen.lock().unwrap().clone();
    assert_eq!(during.len(), 1, "{during:#?}");
    assert_eq!(during[0].subject.as_deref(), Some("fidelity"));
    assert_eq!(during[0].state, "running");
    assert_eq!(during[0].running, 2, "one seed per person checked");
    let id = during[0].id.clone();
    assert!(JobTable::new(&db).queue().unwrap().is_empty());
    let report = JobTable::new(&db).report(&id, t0()).unwrap().unwrap();
    assert_eq!(report.done.len(), 2);
    assert!(report.failed.is_empty());
}

// ---------------------------------------------------------------------------
// Build 7: the split is frozen during the cooldown, so an import cannot move the cases
// read into the earlier slices.

#[test]
fn the_split_is_frozen_during_the_cooldown() {
    let most = [ann(440), cal(340)];
    let fx = Fixture::new(&[ann(340), cal(340)], &most, prompts("A"));
    let (_root, db) = folder("frozen");
    let f = Fidelity::open(&db).unwrap();
    f.tick(&fx, t0()).unwrap();
    let read = f.reads().unwrap()[0].clone();
    assert_eq!(read.person.as_str(), "ann");

    fx.import(&most);
    let dates = fx.dates(t0()).unwrap();
    let ann_dates: Vec<_> = dates
        .iter()
        .filter(|d| d.person.as_str() == "ann")
        .cloned()
        .collect();
    let moved = Split::new(ann_dates).unwrap();
    assert!(
        moved.check_from() > read.check_from,
        "the import moves a fresh cut"
    );

    let inside = f
        .slices(&e("ann"), &dates, t0().plus(days(10)))
        .unwrap()
        .unwrap();
    assert_eq!(inside.compare_before, read.check_from, "{inside:?}");
    assert_eq!(inside.tune_before, read.accept_from);
    assert_eq!(inside.frozen_until, Some(read.at.plus(days(30))));

    let after = f
        .slices(&e("ann"), &dates, t0().plus(days(30)))
        .unwrap()
        .unwrap();
    assert_eq!(after.compare_before, moved.check_from());
    assert_eq!(after.frozen_until, None);
}

// ---------------------------------------------------------------------------
// Builds 8 and 9: the first check runs at once; the claim on a read, with its time and
// last stimulus, is stored before any answer is loaded; a failure refunds nothing.

#[test]
fn a_read_is_claimed_before_answers_load_and_a_failure_refunds_nothing() {
    let people = [ann(340), cal(340)];
    let fx = Fixture::new(&people, &people, prompts("A"));
    let (_root, db) = folder("claim");
    let claimed_first = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (db2, claimed2) = (db.clone(), claimed_first.clone());
    fx.at_load(move || {
        *claimed2.lock().unwrap() = Fidelity::open(&db2).unwrap().reads().unwrap();
    });
    fx.down.store(true, std::sync::atomic::Ordering::SeqCst);
    let f = Fidelity::open(&db).unwrap();
    let ticked = f.tick(&fx, t0()).unwrap();

    // The first check ran at once, and its reads were on record before the answers.
    let before = claimed_first.lock().unwrap().clone();
    assert_eq!(before.len(), 2, "{ticked:#?}");
    for read in &before {
        assert_eq!(read.at, t0());
        assert_eq!(read.last_checked, None, "both are first checks");
        assert!(read.last_stimulus >= read.check_from);
    }
    let results = f.results(&e("ann")).unwrap();
    assert_eq!(results[0].verdict, Verdict::Interrupted, "{results:#?}");

    // The endpoint is back the next day: the read stays spent.
    fx.down.store(false, std::sync::atomic::Ordering::SeqCst);
    f.tick(&fx, t0().plus(days(1))).unwrap();
    assert_eq!(f.reads().unwrap().len(), 2);
    assert_eq!(fx.loads(), 1);
    let gate = f
        .decide(&e("ann"), Some(&fx.current()), t0().plus(days(1)))
        .unwrap();
    assert!(!gate.open);
}

/// Package 2.3 checks every card at the batch's earliest cut, the card's own version
/// included. A card recorded too late is found before the claim: it spends no read, and
/// is not lent to the swap check either.
#[test]
fn a_card_that_came_after_the_cut_spends_no_read() {
    let people = [ann(340), cal(340)];
    let fx = Fixture::new(&people, &people, prompts("A"));
    *fx.late_card.lock().unwrap() = Some("cal");
    let (_root, db) = folder("late-card");
    let f = Fidelity::open(&db).unwrap();
    let ticked = f.tick(&fx, t0()).unwrap();

    assert_eq!(reads_of(&f, "cal"), 0, "{ticked:#?}");
    let cal = f.status(&e("cal")).unwrap();
    assert_eq!(
        cal.waiting,
        Some(Waiting::NoCard { activation: 1 }),
        "{cal:#?}"
    );
    // Ann is checked, with no other card to swap in: her check completes and fails.
    assert_eq!(reads_of(&f, "ann"), 1);
    let results = f.results(&e("ann")).unwrap();
    assert_eq!(results[0].verdict, Verdict::Failed, "{results:#?}");
    assert_eq!(results[0].shortfalls, ["no_card_to_swap"], "{results:#?}");
}

// ---------------------------------------------------------------------------
// The job is registered on the scheduler through package 1.4's registry, and runs there.

static WIRED: OnceLock<Fixture> = OnceLock::new();

struct Wired;

impl Wire for Wired {
    fn inputs(_: &Db) -> Option<Box<dyn Inputs + '_>> {
        Some(Box::new(WIRED.get().expect("the fixture is set")))
    }
}

#[test]
fn the_job_is_registered_and_runs_on_the_scheduler() {
    let people = [ann(340), cal(340)];
    WIRED
        .set(Fixture::new(&people, &people, prompts("A")))
        .ok()
        .unwrap();
    // Beside the other modules' jobs, its name is its own.
    let jobs = Jobs::new(vec![
        schedule::snapshot::module(),
        learn::job::module::<learn::job::Packs>(),
        job::module::<Wired>(),
    ])
    .unwrap();
    let spec = jobs.get("fidelity").expect("registered");
    assert_eq!(spec.every, cadence::EVERY_30_MINUTES);
    assert_eq!(spec.stage, Stage::Review);
    assert_eq!(jobs.module_of("fidelity"), Some("fidelity"));

    let (_root, db) = folder("scheduled");
    let scheduler = Scheduler::new(Jobs::new(vec![job::module::<Wired>()]).unwrap());
    scheduler.start(&db, t0()).unwrap();
    let ran = scheduler.run_due(&db, t0()).unwrap();
    assert!(
        ran.iter()
            .any(|r| matches!(r, Ran::Done { name } if *name == "fidelity")),
        "{ran:?}"
    );
    let f = Fidelity::open(&db).unwrap();
    assert_eq!(f.reads().unwrap().len(), 2);
    assert!(f.decide(&e("ann"), None, t0()).unwrap().open);

    // Unwired, the job reads nothing and fails nothing.
    let (_root, db) = folder("unwired");
    let scheduler = Scheduler::new(Jobs::new(vec![job::module::<job::Unwired>()]).unwrap());
    scheduler.start(&db, t0()).unwrap();
    let ran = scheduler.run_due(&db, t0()).unwrap();
    assert!(matches!(ran.as_slice(), [Ran::Done { .. }]), "{ran:?}");
    assert!(Fidelity::open(&db).unwrap().reads().unwrap().is_empty());
}
