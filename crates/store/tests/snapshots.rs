//! Done when 6: an eighth snapshot removes the oldest. Builds 6: snapshots are local
//! copies of the database, seven kept.

mod support;

use kernel::api::{Cut, LogId, Row, Store};
use kernel::nouns::{Span, Time};
use store::{Db, SNAPSHOTS_KEPT};
use support::*;

fn day(n: i64) -> Time {
    t("2026-03-01T03:00:00Z").plus(Span(n * 86_400))
}

#[test]
fn an_eighth_snapshot_removes_the_oldest() {
    assert_eq!(SNAPSHOTS_KEPT, 7);
    let db = fresh("snapshots");
    let mut made = Vec::new();
    for n in 0..7 {
        made.push(db.snapshot(day(n)).unwrap());
    }
    assert_eq!(db.snapshots().unwrap(), made, "seven kept, oldest first");

    let eighth = db.snapshot(day(7)).unwrap();
    let kept = db.snapshots().unwrap();
    assert_eq!(kept.len(), 7);
    assert!(!made[0].exists(), "the oldest is gone");
    assert_eq!(kept[..6], made[1..]);
    assert_eq!(kept[6], eighth);
    let on_disk = std::fs::read_dir(db.root().join("snapshots"))
        .unwrap()
        .count();
    assert_eq!(on_disk, 7, "nothing else is left in snapshots/");
}

#[test]
fn a_snapshot_is_a_copy_of_the_database_at_that_time() {
    let db = fresh("snapshot-copy");
    let at = t("2026-03-02T08:00:00Z");
    append_event(
        &db,
        LogId::Observed,
        &note("e-1", at, &["people/ines-okafor"], "before"),
    );
    let snap = db.snapshot(at).unwrap();
    let later = t("2026-03-03T08:00:00Z");
    append_event(
        &db,
        LogId::Observed,
        &note("e-2", later, &["people/ines-okafor"], "after"),
    );

    // A snapshot opens as a data folder of its own.
    let copy = scratch("snapshot-opened");
    std::fs::create_dir_all(&copy).unwrap();
    std::fs::copy(&snap, copy.join("rehearsal.db")).unwrap();
    let old = Db::open(&copy).unwrap();
    let rows = old
        .read(
            LogId::Observed,
            &Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap();
    assert_eq!(rows.rows.len(), 1);
    assert!(matches!(&rows.rows[0], Row::Event(e) if e.id.as_str() == "e-1"));

    // Two snapshots at one time would hide the order; the second is refused.
    assert!(db.snapshot(at).is_err());
}
