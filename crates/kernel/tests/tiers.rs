//! Done when 6: the toy pack is reported at tier 2. With its fixtures removed it is at
//! tier 1. With an attribute that nothing reads it does not load.

mod support;

use std::fs;

use kernel::schema::checks::{PointCheck, Tier, check_pack};
use support::{edit, toy_copy, toy_dir, toy_forms};

#[test]
fn the_toy_pack_is_at_tier_2() {
    let report = check_pack(&toy_dir(), &[], &toy_forms(), &[]);
    assert_eq!(report.tier, Tier::Runs, "{:#?}", report.reasons);
    assert!(report.reasons.is_empty(), "{:#?}", report.reasons);
}

#[test]
fn without_its_fixtures_the_toy_pack_is_at_tier_1() {
    let dir = toy_copy("no-fixtures");
    fs::remove_dir_all(dir.join("fixtures")).unwrap();
    let report = check_pack(&dir, &[], &toy_forms(), &[]);
    assert_eq!(report.tier, Tier::Loads, "{:#?}", report.reasons);
    assert!(
        report.reasons.iter().any(|r| r.contains("fixtures")),
        "{:#?}",
        report.reasons
    );
}

#[test]
fn with_an_attribute_nothing_reads_the_toy_pack_does_not_load() {
    let dir = toy_copy("unread-attribute");
    edit(
        &dir,
        "kinds/tank.yaml",
        "attributes:\n",
        "attributes:\n  colour:\n    type: text\n    about: the colour of the tank\n",
    );
    let report = check_pack(&dir, &[], &toy_forms(), &[]);
    assert_eq!(report.tier, Tier::Rejected, "{:#?}", report.reasons);
    assert!(
        report
            .reasons
            .iter()
            .any(|r| r.contains("colour") && r.contains("nothing reads")),
        "{:#?}",
        report.reasons
    );
}

#[test]
fn a_run_that_no_longer_reproduces_drops_the_pack_to_tier_1() {
    let dir = toy_copy("changed-run");
    edit(
        &dir,
        "fixtures/run.yaml",
        "seed: 20261210",
        "seed: 20261211",
    );
    let report = check_pack(&dir, &[], &toy_forms(), &[]);
    assert_eq!(report.tier, Tier::Loads, "{:#?}", report.reasons);
    assert!(
        report
            .reasons
            .iter()
            .any(|r| r.contains("does not reproduce")),
        "{:#?}",
        report.reasons
    );
}

#[test]
fn a_settle_fixture_that_reads_wrong_drops_the_pack_to_tier_1() {
    let dir = toy_copy("wrong-settle");
    edit(
        &dir,
        "fixtures/settle.yaml",
        "expect: {value: 66}",
        "expect: {value: 65}",
    );
    let report = check_pack(&dir, &[], &toy_forms(), &[]);
    assert_eq!(report.tier, Tier::Loads, "{:#?}", report.reasons);
    assert!(
        report
            .reasons
            .iter()
            .any(|r| r.contains("_toy/level_at-v1")),
        "{:#?}",
        report.reasons
    );
}

#[test]
fn a_library_crate_adds_the_check_for_a_point_it_owns() {
    let refuse = |_: &kernel::schema::Pack, _: &kernel::schema::fixtures::Fixtures| {
        vec!["no source reads twice to the same events".to_owned()]
    };
    let extra = [PointCheck {
        point: "source",
        check: &refuse,
    }];
    let report = check_pack(&toy_dir(), &[], &toy_forms(), &extra);
    assert_eq!(report.tier, Tier::Loads);
    assert!(
        report.reasons.iter().any(|r| r.starts_with("source: ")),
        "{:#?}",
        report.reasons
    );
}
