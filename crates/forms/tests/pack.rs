//! Done when 3, through the engine: an invented pack that uses every shipped form loads,
//! builds each behaviour from its form, and replays its seeded run byte for byte on one
//! thread and on four. That is the kernel's own tier 2 check.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use kernel::engine::{log_bytes, run_set};
use kernel::schema::checks::{Tier, check_pack};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/_forms")
}

fn expected_run() -> Vec<u8> {
    let pack = load_pack(&dir(), &[]).expect("the pack loads");
    let fixtures = load_fixtures(&pack).expect("its fixtures load");
    let run = fixtures.run.as_ref().expect("it has a seeded run");
    let history = fixtures.history(&run.frame);
    let runs = run_set(
        &fixtures.world,
        &forms::all(),
        &history,
        &run.frame,
        &run.choice,
        run.runs,
        1,
    )
    .expect("the run plays");
    log_bytes(&runs)
}

#[test]
fn a_pack_on_every_shipped_form_replays_its_seeded_run_byte_for_byte() {
    let report = check_pack(&dir(), &[], &forms::all(), &[]);
    assert_eq!(report.reasons, Vec::<String>::new());
    assert_eq!(report.tier, Tier::Runs);
}

#[test]
fn the_pack_uses_every_shipped_form_and_its_run_reaches_each_one() {
    let pack = load_pack(&dir(), &[]).expect("the pack loads");
    let used: BTreeSet<&str> = pack
        .schema
        .behaviours
        .values()
        .map(|b| b.form.as_str())
        .collect();
    let shipped: BTreeSet<&str> = forms::shipped().iter().map(|(s, _)| s.form).collect();
    assert_eq!(used, shipped);

    let log = String::from_utf8(expected_run()).unwrap();
    for b in pack.schema.behaviours.values() {
        for e in &b.emits {
            assert!(
                log.contains(&format!("\"type\": \"{e}\"")),
                "no run reached {}",
                b.behaviour
            );
        }
    }
}

#[test]
#[ignore = "writes fixtures/expected-run.json; run it only when the pack's run is meant to change"]
fn write_the_expected_run() {
    fs::write(dir().join("fixtures/expected-run.json"), expected_run()).unwrap();
}
