//! Code is off until you allow it, and permission belongs to one content hash (sentences
//! 6 and 13; Done when 1, second half), on packs installed through package 3.6.

mod support;

use std::sync::Arc;

use kernel::api::Observer;
use kernel::nouns::{Time, Value};
use kernel::questions::{Log, Reading};
use support::{Body, Code, component, fresh, install, pack_files};
use wasm_host::adapters::CodeObserver;
use wasm_host::{Host, Kind, Refusal, allow, permitted, review, start};

const NOW: Time = Time(1_765_000_000);

fn reading(text: &str) -> String {
    serde_json::to_string(&Reading::Value {
        value: Value::Text(text.into()),
        cites: vec![],
    })
    .unwrap()
}

fn tally(says: &str) -> Code {
    Code {
        name: "tally",
        kind: Kind::Observer,
        bytes: component(Kind::Observer, &[], Body::Reply(reading(says))),
    }
}

fn log() -> Log {
    Log {
        events: vec![],
        read_to: NOW,
        now: NOW,
    }
}

fn off(r: Result<impl std::fmt::Debug, Refusal>) -> String {
    match r {
        Err(Refusal::Off(why)) => why,
        other => panic!("expected the code to be off, got {other:?}"),
    }
}

fn pack_list_says(db: &store::Db) -> String {
    let schema =
        support::installed(db)
            .into_iter()
            .fold(kernel::schema::Schema::default(), |mut s, p| {
                s.merge(&p.schema);
                s
            });
    intake::packs::list(db, &schema).unwrap()[0].detail.clone()
}

#[test]
fn code_is_off_until_you_allow_it_and_then_it_runs() {
    let d = fresh();
    let hash = install(&d.db, &pack_files("tp", &[tally("yes")], "one"));
    let why = off(start(&d.db, "tp", Host::default()));
    assert!(why.contains("rehearsal pack allow tp"), "{why}");
    assert!(pack_list_says(&d.db).ends_with("code off"));

    let shown = review(&d.db, "tp").unwrap();
    assert_eq!(shown.hash, hash);
    assert!(!shown.allowed);
    assert_eq!(shown.components.len(), 1);
    let check = shown.components[0].check.as_ref().unwrap();
    assert_eq!(check.kind, Kind::Observer);
    assert!(check.imports.is_empty());

    allow(&d.db, "tp", &hash, NOW).unwrap();
    assert!(review(&d.db, "tp").unwrap().allowed);
    assert!(pack_list_says(&d.db).ends_with("code allowed"));
    let running = Arc::new(start(&d.db, "tp", Host::default()).unwrap());
    let observer = CodeObserver::new(running, "tp/tally");
    assert_eq!(
        observer.read(&log()),
        Reading::Value {
            value: Value::Text("yes".into()),
            cites: vec![]
        }
    );
}

#[test]
fn permission_belongs_to_one_content_hash_and_an_update_turns_it_off() {
    let d = fresh();
    let first = install(&d.db, &pack_files("tp", &[tally("yes")], "one"));
    allow(&d.db, "tp", &first, NOW).unwrap();
    let running = start(&d.db, "tp", Host::default()).unwrap();
    assert!(running.alive(&d.db));

    // A new commit of the pack, the same code: a new hash, so the code is off again, and
    // what was running stops.
    let second = install(&d.db, &pack_files("tp", &[tally("yes")], "two"));
    assert_ne!(first, second);
    off(start(&d.db, "tp", Host::default()));
    off(permitted(&d.db, "tp"));
    assert!(!running.alive(&d.db));
    assert!(pack_list_says(&d.db).ends_with("code off"));

    // Allowing the new commit lets it run; going back to the first commit needs no new yes,
    // because that hash was allowed.
    allow(&d.db, "tp", &second, NOW).unwrap();
    assert!(start(&d.db, "tp", Host::default()).is_ok());
    let back = install(&d.db, &pack_files("tp", &[tally("yes")], "one"));
    assert_eq!(back, first);
    assert!(start(&d.db, "tp", Host::default()).is_ok());
}

#[test]
fn a_yes_counts_only_for_the_hash_you_were_shown() {
    let d = fresh();
    let shown = install(&d.db, &pack_files("tp", &[tally("yes")], "one"));
    // The pack is upgraded between what you read and your yes.
    install(&d.db, &pack_files("tp", &[tally("no")], "one"));
    let why = off(allow(&d.db, "tp", &shown, NOW));
    assert!(why.contains("changed since it was shown"), "{why}");
    off(start(&d.db, "tp", Host::default()));
}

#[test]
fn a_pack_whose_component_asks_for_a_file_or_the_network_cannot_be_allowed() {
    for (import, what) in [
        ("wasi:filesystem/types@0.2.0", "a file"),
        ("wasi:sockets/tcp@0.2.0", "the network"),
    ] {
        let d = fresh();
        let reach = Code {
            name: "tally",
            kind: Kind::Observer,
            bytes: component(Kind::Observer, &[import], Body::Reply(reading("yes"))),
        };
        let hash = install(&d.db, &pack_files("tp", &[reach], "one"));
        let shown = review(&d.db, "tp").unwrap();
        assert!(
            shown.refused().unwrap().contains(what),
            "{:?}",
            shown.refused()
        );
        let why = off(allow(&d.db, "tp", &hash, NOW));
        assert!(why.contains(what) && why.contains(import), "{why}");
        off(start(&d.db, "tp", Host::default()));
    }
}

#[test]
fn bytes_changed_on_disk_since_you_allowed_them_do_not_run() {
    let d = fresh();
    let hash = install(&d.db, &pack_files("tp", &[tally("yes")], "one"));
    allow(&d.db, "tp", &hash, NOW).unwrap();
    let other = component(Kind::Observer, &[], Body::Reply(reading("no")));
    support::write(
        &support::folder(&d.db, "tp").join("code/tally.wasm"),
        &other,
    );
    let why = off(start(&d.db, "tp", Host::default()));
    assert!(why.contains("changed on disk"), "{why}");
}

#[test]
fn an_archived_pack_runs_nothing() {
    let d = fresh();
    let hash = install(&d.db, &pack_files("tp", &[tally("yes")], "one"));
    allow(&d.db, "tp", &hash, NOW).unwrap();
    d.db.archive_pack("tp", NOW).unwrap();
    let why = off(start(&d.db, "tp", Host::default()));
    assert!(why.contains("archived"), "{why}");
}

#[test]
fn a_component_that_does_not_say_its_kind_cannot_be_allowed() {
    let d = fresh();
    let bytes = component(Kind::Observer, &[], Body::Reply(reading("yes")));
    let mut files = pack_files("tp", &[tally("yes")], "one");
    files[0].1 = format!(
        "pack: tp\nversion: 1.0.0\nkernel: '>=1.0 <2.0'\ncode:\n  - {{name: tally, hash: {}}}\n",
        wasm_host::hash_of(&bytes)
    )
    .into_bytes();
    let hash = install(&d.db, &files);
    let why = off(allow(&d.db, "tp", &hash, NOW));
    assert!(why.contains("does not say its kind"), "{why}");
}
