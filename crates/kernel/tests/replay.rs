//! Done when 2: the toy pack's seeded run replays byte for byte: same frame, same log,
//! on repeated runs and with different thread counts.

mod support;

use std::fs;

use kernel::api::simulate;
use kernel::engine::{log_bytes, run_set};
use support::{MemStore, toy, toy_dir, toy_forms};

#[test]
fn the_toy_run_replays_byte_for_byte_whatever_the_thread_count() {
    let (_pack, fixtures) = toy();
    let run = fixtures
        .run
        .as_ref()
        .expect("the toy pack has a seeded run");
    let forms = toy_forms();
    let history = fixtures.history(&run.frame);

    let play = |threads: usize| {
        let runs = run_set(
            &fixtures.world,
            &forms,
            &history,
            &run.frame,
            &run.choice,
            run.runs,
            threads,
        )
        .expect("the toy run plays");
        log_bytes(&runs)
    };

    let first = play(1);
    for threads in [1, 2, 3, 8] {
        for _ in 0..3 {
            assert!(
                play(threads) == first,
                "the log changed with {threads} threads"
            );
        }
    }

    let expected = fs::read(toy_dir().join("fixtures").join(&run.expected)).expect("expected log");
    assert!(
        first == expected,
        "the run no longer matches fixtures/{}",
        run.expected
    );
}

#[test]
fn the_toy_run_is_not_trivial() {
    let (_pack, fixtures) = toy();
    let run = fixtures.run.as_ref().unwrap();
    let runs = run_set(
        &fixtures.world,
        &toy_forms(),
        &fixtures.history(&run.frame),
        &run.frame,
        &run.choice,
        run.runs,
        4,
    )
    .unwrap();
    assert_eq!(runs.len() as u64, run.runs);
    // Seeds differ, so runs differ: some reach the tank, some do not.
    let lengths: std::collections::BTreeSet<usize> = runs.iter().map(|r| r.events.len()).collect();
    assert!(
        lengths.len() > 1,
        "every run produced the same number of events: {lengths:?}"
    );
    assert!(
        runs.iter()
            .any(|r| r.events.iter().any(|e| e.kind.as_str() == "_toy/level"))
    );
}

#[test]
fn simulate_gives_the_same_log_for_the_same_frame() {
    let (_pack, fixtures) = toy();
    let run = fixtures.run.as_ref().unwrap();
    let store = MemStore::with_events(&fixtures.events);
    let forms = toy_forms();
    let a = simulate(&store, &fixtures.world, &forms, &run.frame, &run.choice).unwrap();
    let b = simulate(&store, &fixtures.world, &forms, &run.frame, &run.choice).unwrap();
    assert!(log_bytes(std::slice::from_ref(&a)) == log_bytes(std::slice::from_ref(&b)));
    // The verb's single run is the first run of the set.
    let set = run_set(
        &fixtures.world,
        &forms,
        &fixtures.history(&run.frame),
        &run.frame,
        &run.choice,
        1,
        1,
    )
    .unwrap();
    assert!(log_bytes(&set) == log_bytes(std::slice::from_ref(&a)));
}

/// Writes the expected log. Run by hand, once, when the toy world changes:
/// `cargo test -p kernel --test replay -- --ignored write_expected_run`
#[test]
#[ignore]
fn write_expected_run() {
    let (_pack, fixtures) = toy();
    let run = fixtures.run.as_ref().unwrap();
    let runs = run_set(
        &fixtures.world,
        &toy_forms(),
        &fixtures.history(&run.frame),
        &run.frame,
        &run.choice,
        run.runs,
        1,
    )
    .unwrap();
    fs::write(
        toy_dir().join("fixtures").join(&run.expected),
        log_bytes(&runs),
    )
    .unwrap();
}
