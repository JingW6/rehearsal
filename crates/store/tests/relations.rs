//! Issue 63: relations kept in the store beside the entities they join. A relation is
//! typed and dated; one its kinds do not declare is refused; ending it is a new version
//! of the same row; and erasing an entity at either end leaves no relation naming it.
//!
//! The world is the toy pack's: tank A is fed by pump P-001. Nothing in it is a person.

mod support;

use std::collections::BTreeMap;

use kernel::nouns::{Entity, EntityId, KindId, Relation, RelationTypeId, Time, Value};
use store::{Db, Target};
use support::*;

fn thing(id: &str, kind: &str, key: &str, value: &str) -> Entity {
    Entity {
        id: EntityId::new(id),
        kind: KindId::new(kind),
        keys: BTreeMap::from([(key.to_owned(), value.to_owned())]),
        stated: if kind == "_toy/tank" {
            BTreeMap::from([("capacity".to_owned(), Value::Number(100.0))])
        } else {
            BTreeMap::new()
        },
    }
}

fn fed_by(from: &str, to: &str, since: Time) -> Relation {
    Relation {
        kind: RelationTypeId::new("_toy/fed_by"),
        from: EntityId::new(from),
        to: EntityId::new(to),
        since,
        until: None,
    }
}

/// The toy kinds, tanks A and B and the pump, in a new data folder.
fn plant(name: &str) -> Db {
    let db = fresh(name);
    let at = t("2026-03-01T08:00:00Z");
    for kind in toy_kinds() {
        db.put_kind(&kind, at).unwrap();
    }
    for e in [
        thing("tank-a", "_toy/tank", "tag", "A"),
        thing("tank-b", "_toy/tank", "tag", "B"),
        thing("pump-1", "_toy/pump", "serial", "P-001"),
    ] {
        db.put_entity(&e, at).unwrap();
    }
    db
}

#[test]
fn a_relation_is_kept_and_read_back_and_stating_it_again_changes_nothing() {
    let db = plant("relations-kept");
    let at = t("2026-03-01T09:00:00Z");
    let r = fed_by("tank-a", "pump-1", t("2026-01-01T00:00:00Z"));
    assert!(db.relations().unwrap().is_empty());
    db.put_relation(&r, at).unwrap();
    assert_eq!(db.relations().unwrap(), vec![r.clone()]);
    db.put_relation(&r, at.plus(kernel::nouns::Span(60)))
        .unwrap();
    assert_eq!(db.relations().unwrap(), vec![r.clone()]);
    let versions: i64 = db
        .read_sql(|c| c.query_row("SELECT max(version) FROM relations", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(versions, 1);

    // Ending it is the next version of the same row.
    let ended = Relation {
        until: Some(t("2026-03-05T00:00:00Z")),
        ..r.clone()
    };
    db.put_relation(&ended, t("2026-03-05T00:00:00Z")).unwrap();
    assert_eq!(db.relations().unwrap(), vec![ended]);
    let (rows, version): (i64, i64) = db
        .read_sql(|c| {
            c.query_row("SELECT count(*), max(version) FROM relations", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
        })
        .unwrap();
    assert_eq!((rows, version), (1, 2));
}

#[test]
fn a_relation_its_kinds_do_not_declare_is_refused() {
    let db = plant("relations-refused");
    let at = t("2026-03-01T09:00:00Z");
    let since = t("2026-01-01T00:00:00Z");
    for (bad, why) in [
        (
            fed_by("pump-1", "tank-a", since),
            "a pump declares no fed_by",
        ),
        (fed_by("tank-a", "tank-b", since), "fed_by goes to a pump"),
        (fed_by("tank-a", "pump-9", since), "pump-9 is not stored"),
        (fed_by("tank-z", "pump-1", since), "tank-z is not stored"),
        (
            Relation {
                kind: RelationTypeId::new("_toy/drains"),
                ..fed_by("tank-a", "pump-1", since)
            },
            "no kind declares drains",
        ),
        (
            Relation {
                until: Some(since),
                ..fed_by("tank-a", "pump-1", since)
            },
            "it ends when it starts",
        ),
    ] {
        assert!(db.put_relation(&bad, at).is_err(), "{why}: {bad:?}");
    }
    assert!(db.relations().unwrap().is_empty());
}

#[test]
fn erasing_an_entity_leaves_no_relation_naming_it_and_every_row_in_place() {
    let db = plant("relations-erased");
    let at = t("2026-03-01T09:00:00Z");
    let since = t("2026-01-01T00:00:00Z");
    db.put_relation(&fed_by("tank-a", "pump-1", since), at)
        .unwrap();
    db.put_relation(&fed_by("tank-b", "pump-1", since), at)
        .unwrap();
    let before = row_counts(&db.db_path());

    db.erase(&Target::Entity(EntityId::new("tank-a"))).unwrap();
    assert_eq!(
        db.relations().unwrap(),
        vec![fed_by("tank-b", "pump-1", since)]
    );
    assert_eq!(row_counts(&db.db_path()), before, "every row stays");
    for (table, cell) in every_cell(&db.db_path()) {
        assert!(
            !(table == "relations" && cell.contains("tank-a")),
            "tank-a is left in relations: {cell}"
        );
    }

    // The other end too.
    db.erase(&Target::Entity(EntityId::new("pump-1"))).unwrap();
    assert!(db.relations().unwrap().is_empty());
    for (table, cell) in every_cell(&db.db_path()) {
        assert!(
            !(table == "relations" && cell.contains("pump-1")),
            "pump-1 is left in relations: {cell}"
        );
    }
}
