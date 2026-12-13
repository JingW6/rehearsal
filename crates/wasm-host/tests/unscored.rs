//! Forecasts from a component start unscored (sentence 6; design §03 "A new combination
//! is a new model"): a component's version in a set-up key is its content hash.

mod support;

use support::ledger::{badged, schema, score, setup};
use support::{Body, Code, component, fresh, install, pack_files};
use wasm_host::{Kind, hash_of, observer_key};

fn tally(says: &str) -> Code {
    Code {
        name: "tally",
        kind: Kind::Observer,
        bytes: component(Kind::Observer, &[], Body::Reply(says.into())),
    }
}

fn manifest_code(db: &store::Db) -> Option<String> {
    support::installed(db)
        .into_iter()
        .find(|p| p.manifest.pack == "tp")
        .and_then(|p| p.manifest.code)
}

fn key(db: &store::Db) -> kernel::ledger::ObserverKey {
    let all = schema(db).event_types.into_keys();
    observer_key(manifest_code(db).as_deref(), "tp", "tp/tally", all)
}

/// The set-up the pack pin keeps for the template, as package 3.6 stores it.
fn pinned_setup(db: &store::Db) -> String {
    db.read_sql(|c| {
        c.query_row(
            "SELECT setup FROM pack_badges WHERE pack = 'tp' AND template = 'tp/ready-v1'",
            [],
            |r| r.get(0),
        )
    })
    .unwrap()
}

#[test]
fn a_components_version_in_its_set_up_key_is_its_content_hash() {
    let d = fresh();
    let one = tally("one");
    install(&d.db, &pack_files("tp", std::slice::from_ref(&one), "a"));
    let k = key(&d.db);
    assert_eq!(k.version, format!("sha256:{}", hash_of(&one.bytes)));
    assert_eq!(k.reads, vec![kernel::nouns::EventType::new("message")]);
    let first = setup(&d.db, "tp/ready-v1", k);
    assert_eq!(pinned_setup(&d.db), first.digest());

    // A change elsewhere in the pack keeps the set-up and its record.
    install(&d.db, &pack_files("tp", std::slice::from_ref(&one), "b"));
    assert_eq!(setup(&d.db, "tp/ready-v1", key(&d.db)), first);
    assert_eq!(pinned_setup(&d.db), first.digest());

    // A new component is a new set-up, however small the change.
    install(&d.db, &pack_files("tp", &[tally("two")], "b"));
    let second = setup(&d.db, "tp/ready-v1", key(&d.db));
    assert_ne!(second, first);
    assert_eq!(pinned_setup(&d.db), second.digest());
}

#[test]
fn forecasts_from_a_component_start_unscored() {
    let d = fresh();
    install(&d.db, &pack_files("tp", &[tally("one")], "a"));
    let first = setup(&d.db, "tp/ready-v1", key(&d.db));
    assert!(!badged(&d.db, &first), "a component starts unscored");
    score(&d.db, "tp/ready-v1", &first, 0, 30);
    assert!(
        badged(&d.db, &first),
        "30 well-scored forecasts earn the badge"
    );

    install(&d.db, &pack_files("tp", &[tally("two")], "a"));
    let second = setup(&d.db, "tp/ready-v1", key(&d.db));
    assert!(
        !badged(&d.db, &second),
        "the record earned by one component does not follow the pack to the next"
    );
}
