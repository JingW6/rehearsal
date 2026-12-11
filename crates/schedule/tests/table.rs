//! Builds 5: the job table. A job is queued, running, done or failed; each seed has its
//! own state and tries; jobs in flight go back in the queue at restart.

mod support;

use schedule::{JobTable, SeedState, TRIES_PER_SEED};
use store::Db;
use support::*;

fn states(table: &JobTable<'_>, job: &str) -> Vec<(u32, SeedState, u32)> {
    table
        .seeds(job)
        .unwrap()
        .into_iter()
        .map(|s| (s.seed, s.state, s.tries))
        .collect()
}

#[test]
fn a_new_job_is_queued_with_every_seed_queued_and_no_tries() {
    let db = fresh("table-new");
    let table = JobTable::new(&db);
    let now = t("2026-12-01T09:00:00Z");
    table
        .create("compare-1", 3, Some("situation/atlas"), None, now)
        .unwrap();

    assert_eq!(
        table.job_state("compare-1").unwrap().as_deref(),
        Some("queued")
    );
    assert_eq!(
        states(&table, "compare-1"),
        vec![
            (0, SeedState::Queued, 0),
            (1, SeedState::Queued, 0),
            (2, SeedState::Queued, 0),
        ]
    );
    assert!(
        table.create("compare-1", 3, None, None, now).is_err(),
        "a job id is used once"
    );
    assert!(
        table.create("empty", 0, None, None, now).is_err(),
        "a job asks for at least one seed"
    );
}

#[test]
fn a_seed_runs_and_finishes_and_the_job_runs_while_any_seed_does() {
    let db = fresh("table-run");
    let table = JobTable::new(&db);
    let now = t("2026-12-01T09:00:00Z");
    table.create("j", 2, None, None, now).unwrap();

    let lease = table.next("j").unwrap().expect("seed 0 is queued");
    assert_eq!((lease.job(), lease.seed()), ("j", 0));
    assert_eq!(table.job_state("j").unwrap().as_deref(), Some("running"));
    assert!(
        table.start("j", 0).unwrap().is_none(),
        "a running seed is not taken twice"
    );
    table.finish(lease, now).unwrap();

    assert_eq!(
        states(&table, "j"),
        vec![(0, SeedState::Done, 1), (1, SeedState::Queued, 0)]
    );
}

#[test]
fn a_failed_run_is_retried_once_on_the_same_seed_then_shown_as_failed() {
    let db = fresh("table-fail");
    let table = JobTable::new(&db);
    let now = t("2026-12-01T09:00:00Z");
    table.create("j", 1, None, None, now).unwrap();
    assert_eq!(TRIES_PER_SEED, 2);

    let first = table.start("j", 0).unwrap().unwrap();
    assert_eq!(table.fail(first, now).unwrap(), SeedState::Queued);
    assert_eq!(states(&table, "j"), vec![(0, SeedState::Queued, 1)]);

    let second = table.start("j", 0).unwrap().unwrap();
    assert_eq!(table.fail(second, now).unwrap(), SeedState::Failed);
    assert_eq!(states(&table, "j"), vec![(0, SeedState::Failed, 2)]);
    assert!(
        table.start("j", 0).unwrap().is_none(),
        "a failed seed is not tried again"
    );
}

#[test]
fn the_report_waits_for_every_seed_and_counts_each_one_done_or_failed() {
    let db = fresh("table-report");
    let table = JobTable::new(&db);
    let now = t("2026-12-01T09:00:00Z");
    table.create("j", 3, None, None, now).unwrap();

    let a = table.start("j", 0).unwrap().unwrap();
    table.finish(a, now).unwrap();
    assert!(
        table.report("j", now).unwrap().is_none(),
        "no report while seeds are queued"
    );

    for _ in 0..TRIES_PER_SEED {
        let b = table.start("j", 1).unwrap().unwrap();
        table.fail(b, now).unwrap();
    }
    let c = table.start("j", 2).unwrap().unwrap();
    assert!(
        table.report("j", now).unwrap().is_none(),
        "no report while a seed runs"
    );
    table.finish(c, now).unwrap();

    let report = table
        .report("j", now)
        .unwrap()
        .expect("every seed has an end");
    assert_eq!(report.asked, 3);
    assert_eq!(report.done, vec![0, 2]);
    assert_eq!(report.failed, vec![1]);
    assert_eq!(table.job_state("j").unwrap().as_deref(), Some("done"));
    assert_eq!(
        table.report("j", now).unwrap(),
        Some(report),
        "asked again, the same"
    );
}

#[test]
fn in_flight_seeds_go_back_in_the_queue_at_restart_and_the_lost_try_is_not_counted() {
    let root = scratch("table-resume");
    let now = t("2026-12-01T09:00:00Z");
    {
        let db = Db::create(&root).unwrap();
        let table = JobTable::new(&db);
        table.create("j", 2, None, None, now).unwrap();
        let first = table.start("j", 0).unwrap().unwrap();
        table.fail(first, now).unwrap();
        let _in_flight = table.start("j", 0).unwrap().unwrap();
        let _other = table.start("j", 1).unwrap().unwrap();
        // The server dies here: the workers and their leases go with it.
    }
    let db = Db::open(&root).unwrap();
    let table = JobTable::new(&db);
    assert_eq!(
        states(&table, "j"),
        vec![(0, SeedState::Running, 2), (1, SeedState::Running, 1)],
        "the table survives the crash"
    );

    assert_eq!(table.resume().unwrap(), 2);
    assert_eq!(
        states(&table, "j"),
        vec![(0, SeedState::Queued, 1), (1, SeedState::Queued, 0)]
    );
    assert_eq!(table.job_state("j").unwrap().as_deref(), Some("queued"));

    // Seed 0 failed once before the crash. A crash is not a failure: it still has its retry.
    let again = table.start("j", 0).unwrap().unwrap();
    assert_eq!(table.fail(again, now).unwrap(), SeedState::Failed);
}

#[test]
fn the_queue_lists_every_job_that_is_not_done_with_its_seed_counts() {
    let db = fresh("table-queue");
    let table = JobTable::new(&db);
    let now = t("2026-12-01T09:00:00Z");
    table.create("a", 2, None, None, now).unwrap();
    table.create("b", 1, None, None, now).unwrap();
    let lease = table.start("a", 1).unwrap().unwrap();
    let done = table.start("b", 0).unwrap().unwrap();
    table.finish(done, now).unwrap();
    table.report("b", now).unwrap().unwrap();

    let queue = table.queue().unwrap();
    assert_eq!(queue.len(), 1, "a finished job leaves the queue: {queue:?}");
    let a = &queue[0];
    assert_eq!(a.id, "a");
    assert_eq!(a.state, "running");
    assert_eq!((a.queued, a.running, a.done, a.failed), (1, 1, 0, 0));
    drop(lease);
}
