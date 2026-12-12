//! Package 4.2 end to end with the real `rehearsal` binary: `recommend` shows the
//! situation Tomas's unanswered ask raised, its choices each with why it is there, and no
//! pick while none is earned; `recommend "<your words>"` opens one from your words; `take`
//! and `dismiss` answer them. Whether `recommend` syncs first is checked on a fixed clock
//! in the server's `tests/situations.rs`: here the binary's own scheduler runs a sync and
//! the triggers at start, so either may come first.
//!
//! The world is the people pack in the data folder's `packs/`, its invented people in
//! the store, its invented fortnight in the observed log and a source read past it. Its
//! reply is assumed, so no run calls a model. The test stops the server it started,
//! through `rehearsal down`, even when it fails.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use kernel::api::{Cursor, LogId, Row, Store};
use kernel::nouns::{SourceId, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use serde_json::Value;
use store::Db;

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-recommend")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn rehearsal(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("the binary runs")
}

fn both(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(out: Output) -> String {
    assert!(out.status.success(), "{}", both(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Stops the server on this folder when the test ends, pass or fail.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = rehearsal(&self.0, &["down"]);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// The people pack, its people and its fortnight, in a new data folder, with the source
/// "mail" read past the fortnight.
fn people_folder(root: &Path) {
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people");
    copy_dir(&pack, &root.join("packs/people"));
    let db = Db::create(root).unwrap();
    let packs = server::wire::packs(root).unwrap();
    let at = Time::parse("2026-03-01T00:00:00Z").unwrap();
    for kind in packs[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    let fixtures = load_fixtures(&load_pack(&pack, &[]).unwrap()).unwrap();
    for entity in fixtures.world.entities.values() {
        db.put_entity(entity, at).unwrap();
    }
    let mut by_time: BTreeMap<Time, Vec<Row>> = BTreeMap::new();
    for e in &fixtures.events {
        by_time
            .entry(e.recorded_at)
            .or_default()
            .push(Row::Event(e.clone()));
    }
    for (at, rows) in by_time {
        db.append(LogId::Observed, at, &rows, None).unwrap();
    }
    let read = Time::parse("2026-03-20T09:00:00Z").unwrap();
    let cursor = Cursor {
        source: SourceId::new("mail"),
        position: "after the fortnight".into(),
        watermark: read,
    };
    db.append(LogId::Observed, read, &[], Some(&cursor))
        .unwrap();
}

/// Tomas's situation, once its choices have been played and it is shown.
fn shown(root: &Path) -> Value {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let reply: Value = serde_json::from_str(&ok(rehearsal(
            root,
            &["recommend", "--wait", "5", "--json"],
        )))
        .unwrap();
        let tomas = reply["situations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["situation"]["subject"] == "tomas")
            .cloned();
        if let Some(card) = tomas.filter(|c| c["situation"]["state"] == "shown") {
            return card;
        }
        assert!(Instant::now() < deadline, "never shown: {reply}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn recommend_shows_the_situation_and_take_and_dismiss_answer_it() {
    let folder = Folder(scratch("recommend"));
    let root = folder.0.clone();
    people_folder(&root);

    let card = shown(&root);
    let id = card["situation"]["id"].as_str().unwrap().to_owned();
    let out = ok(rehearsal(&root, &["recommend", "--wait", "0"]));
    assert!(out.contains(&id), "{out}");
    assert!(
        out.contains("Held back: no scored record"),
        "no pick is shown: {out}"
    );
    assert!(!out.contains("Pick:"), "{out}");
    for choice in [
        "people/person_send_now",
        "people/person_ask_them",
        "people/person_do_nothing",
    ] {
        assert!(out.contains(choice), "{choice}: {out}");
    }
    assert!(out.contains("always listed"), "each choice says why: {out}");
    assert!(out.contains("of runs (80%:"), "shares of runs: {out}");
    assert!(out.contains("What would flip the lead:"), "{out}");
    assert!(out.contains("untested"), "{out}");

    let out = ok(rehearsal(&root, &["take", &id, "people/person_send_now"]));
    assert!(out.contains("Taken: people/person_send_now"), "{out}");
    let again = rehearsal(&root, &["take", &id, "people/person_ask_them"]);
    assert!(!again.status.success(), "{}", both(&again));
    assert!(both(&again).contains("acted"), "{}", both(&again));

    let reply: Value = serde_json::from_str(&ok(rehearsal(
        &root,
        &[
            "recommend",
            "Maya asked me to move our Thursday call",
            "--wait",
            "0",
            "--json",
        ],
    )))
    .unwrap();
    let described = reply["described"].as_str().expect("opened from your words");
    let out = ok(rehearsal(&root, &["dismiss", described]));
    assert!(out.contains(&format!("Dismissed {described}")), "{out}");

    let usage = rehearsal(&root, &["take", &id]);
    assert_eq!(usage.status.code(), Some(2), "{}", both(&usage));
}
