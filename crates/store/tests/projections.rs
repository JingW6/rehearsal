//! Done when 3: projections rebuilt from the logs equal the live ones. Builds 1 and 8:
//! state tables are projections of the logs, and each kind is a typed table.
//!
//! Random histories of records arrive in any order: new records, edits that supersede an
//! earlier version (sometimes before that version has arrived), deletes at the source,
//! records seen twice, entities restated, and erasures. After each history the live
//! projections are read, rebuilt from the logs, and read again.

mod support;

use kernel::api::{LogId, Row, Store};
use kernel::nouns::{EntityId, Span, Value};
use proptest::prelude::*;
use store::{Db, Target};
use support::*;

const PEOPLE: [&str; 3] = ["people/ana-voss", "people/kip-arden", "people/unlisted"];
const WORDS: [&str; 4] = ["ledger", "harbour", "quince", "meadow"];

#[derive(Clone, Debug)]
enum Op {
    /// A record: its id, who it names, its words, the id it supersedes, a tombstone.
    Record {
        id: u8,
        names: Vec<usize>,
        words: usize,
        supersedes: Option<u8>,
        deleted: bool,
    },
    /// An entity restated with new attribute values.
    Restate {
        who: usize,
        hours: u8,
    },
    Erase {
        who: usize,
    },
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (0u8..8, prop::collection::vec(0usize..3, 0..3), 0usize..4,
              prop::option::of(0u8..8), prop::bool::weighted(0.2))
            .prop_map(|(id, names, words, supersedes, deleted)| Op::Record {
                id, names, words, supersedes, deleted
            }),
        1 => (0usize..2, any::<u8>()).prop_map(|(who, hours)| Op::Restate { who, hours }),
        1 => (0usize..3).prop_map(|who| Op::Erase { who }),
    ]
}

fn play(db: &Db, ops: &[Op]) {
    let mut at = t("2026-04-01T08:00:00Z");
    db.put_kind(&person_kind(), at).unwrap();
    db.put_entity(&person(PEOPLE[0], "ana@example.invalid"), at)
        .unwrap();
    db.put_entity(&person(PEOPLE[1], "kip@example.invalid"), at)
        .unwrap();
    for op in ops {
        at = at.plus(Span(60));
        match op {
            Op::Record {
                id,
                names,
                words,
                supersedes,
                deleted,
            } => {
                let names: Vec<&str> = names.iter().map(|n| PEOPLE[*n]).collect();
                let mut e = note(&format!("e-{id}"), at, &names, WORDS[*words]);
                e.supersedes = supersedes.map(|s| kernel::nouns::EventId::new(format!("e-{s}")));
                e.deleted = *deleted;
                db.append(LogId::Observed, at, &[Row::Event(e)], None)
                    .unwrap();
            }
            Op::Restate { who, hours } => {
                let mut p = person(PEOPLE[*who], "restated@example.invalid");
                p.stated
                    .insert("hours".into(), Value::Number(f64::from(*hours)));
                db.put_entity(&p, at).unwrap();
            }
            Op::Erase { who } => {
                db.erase(&Target::Entity(EntityId::new(PEOPLE[*who])))
                    .unwrap();
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn projections_rebuilt_from_the_logs_equal_the_live_ones(ops in prop::collection::vec(op(), 0..24)) {
        let db = fresh("projections");
        play(&db, &ops);
        let live = db.projections().unwrap();
        db.rebuild_projections().unwrap();
        let rebuilt = db.projections().unwrap();
        let root = db.root().to_path_buf();
        drop(db);
        let _ = std::fs::remove_dir_all(root);
        prop_assert_eq!(live, rebuilt);
    }
}

#[test]
fn the_live_projections_follow_versions_and_tombstones() {
    // One history written out, so a reader can see what the projections hold.
    let db = fresh("projections-one");
    let ana = PEOPLE[0];
    let at = |m: i64| t("2026-04-01T08:00:00Z").plus(Span(m * 60));
    db.put_kind(&person_kind(), at(0)).unwrap();
    db.put_entity(&person(ana, "ana@example.invalid"), at(0))
        .unwrap();
    // The edit arrives before the version it replaces.
    let mut edit = note("e-2", at(1), &[ana], "quince, edited");
    edit.supersedes = Some(kernel::nouns::EventId::new("e-1"));
    append_event(&db, LogId::Observed, &edit);
    append_event(&db, LogId::Observed, &note("e-1", at(2), &[ana], "quince"));
    append_event(&db, LogId::Observed, &note("e-3", at(3), &[ana], "meadow"));
    let mut gone = note("e-4", at(4), &[ana], "");
    gone.supersedes = Some(kernel::nouns::EventId::new("e-3"));
    gone.deleted = true;
    append_event(&db, LogId::Observed, &gone);

    assert_eq!(
        db.search("quince").unwrap(),
        vec![kernel::nouns::EventId::new("e-2")]
    );
    assert!(
        db.search("meadow").unwrap().is_empty(),
        "a delete at the source leaves the index"
    );
    let (notes, last): (f64, String) = db
        .read_sql(|c| {
            c.query_row(
                "SELECT notes, last_note FROM \"kind:test/person\" WHERE entity = ?1",
                [ana],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
        })
        .unwrap();
    assert_eq!((notes, last.as_str()), (1.0, "quince, edited"));

    let live = db.projections().unwrap();
    db.rebuild_projections().unwrap();
    assert_eq!(db.projections().unwrap(), live);
}
