//! Package 4.6, Build 2, end to end with the real `rehearsal` binary: `rehearsal answer`
//! lists the check-in question a plan asks once its cue holds, refuses an answer that is
//! not one of its fixed answers, and takes one that is. The binary's own scheduler runs
//! the delivery job at start, on the machine's clock.
//!
//! The world is the people pack in the data folder's `packs/`, its invented people in
//! the store, its invented fortnight in the observed log. No run calls a model, and
//! notifications are off, so nothing is sent to the operating system. The test stops the
//! server it started, through `rehearsal down`, even when it fails.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use advisor::situations::{Advisor, Cue};
use kernel::api::{LogId, Row, Store};
use kernel::nouns::{EntityId, Span, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use serde_json::Value;
use store::Db;

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-answer")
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

/// The people pack, its people and its fortnight, in a new data folder.
fn people_folder(root: &Path) -> Db {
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
    db
}

fn now() -> Time {
    Time(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64,
    )
}

/// The open check-in questions, as `answer --json` lists them.
fn questions(root: &Path) -> Vec<Value> {
    let reply: Value = serde_json::from_str(&ok(rehearsal(root, &["answer", "--json"]))).unwrap();
    reply["questions"].as_array().unwrap().clone()
}

#[test]
fn answer_lists_a_plans_question_and_takes_one_of_its_fixed_answers() {
    let folder = Folder(scratch("answer"));
    let root = folder.0.clone();
    let db = people_folder(&root);
    let now = now();
    let plan = {
        let world = server::wire::world(&db).unwrap();
        let a = Advisor::new(&db, &world, Vec::new()).unwrap();
        let s = a
            .describe(
                "Maya asked me to move our Thursday call",
                Some(&EntityId::new("maya")),
                now.plus(Span(-2 * 3_600)),
            )
            .unwrap();
        a.take(&s.id, "people/person_ask_them", now.plus(Span(-3_600)))
            .unwrap();
        a.plan(
            &s.id,
            Cue::After(Span(60)),
            "did Maya answer?",
            now.plus(Span(2 * 86_400)),
            now.plus(Span(-3_600)),
        )
        .unwrap()
    };
    drop(db);

    // The server starts with the first call; its delivery job asks the plan's question.
    let deadline = Instant::now() + Duration::from_secs(120);
    let id = loop {
        let asked = questions(&root);
        if let Some(q) = asked.iter().find(|q| q["plan"] == plan.id.as_str()) {
            break q["id"].as_str().unwrap().to_owned();
        }
        assert!(Instant::now() < deadline, "never asked: {asked:?}");
        std::thread::sleep(Duration::from_millis(200));
    };

    let out = ok(rehearsal(&root, &["answer"]));
    assert!(out.contains(&id), "{out}");
    assert!(out.contains("did Maya answer?"), "{out}");
    assert!(out.contains("answers: yes | no"), "{out}");

    let wrong = rehearsal(&root, &["answer", &id, "maybe"]);
    assert!(!wrong.status.success(), "{}", both(&wrong));
    assert!(
        both(&wrong).contains("takes one of: yes, no"),
        "{}",
        both(&wrong)
    );

    let out = ok(rehearsal(&root, &["answer", &id, "yes"]));
    assert!(out.contains(&format!("Answered {id}: yes")), "{out}");
    assert!(out.contains("you, in the app"), "{out}");
    assert!(
        questions(&root).iter().all(|q| q["id"] != id.as_str()),
        "answered once, it is no longer asked"
    );

    let usage = rehearsal(&root, &["answer", &id, "yes", "no"]);
    assert_eq!(usage.status.code(), Some(2), "{}", both(&usage));
}
