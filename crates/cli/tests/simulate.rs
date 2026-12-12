//! Package 4.1 end to end with the real `rehearsal` binary: `rehearsal simulate` returns
//! a job id at once for a long job (sentence 9), and `--job` shows the result in shares
//! of runs, never as a chance (sentence 10). Whether it syncs first (sentence 12) is
//! checked on a fixed clock in the server's `tests/simulate.rs`: here the binary's own
//! scheduler runs a sync at start, so either may come first.
//!
//! The world is the people pack in the data folder's `packs/`, its invented people in
//! the store and its invented fortnight in the observed log. Its reply is assumed, so no
//! run calls a model. The test stops the server it started, through `rehearsal down`,
//! even when it fails.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use kernel::api::{LogId, Row, Store};
use kernel::nouns::Time;
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use store::Db;

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-simulate")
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

fn ok(out: Output) -> String {
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{text}");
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
}

#[test]
fn simulate_syncs_first_returns_a_job_and_shows_shares_of_runs() {
    let folder = Folder(scratch("simulate"));
    let root = folder.0.clone();
    people_folder(&root);

    let out = ok(rehearsal(
        &root,
        &[
            "simulate",
            "maya",
            "people/person_send_now",
            "people/person_do_nothing",
            "--situation",
            "the storage cutover date",
            "--runs",
            "8",
            "--max",
            "8",
            "--wait",
            "0",
        ],
    ));
    let job = out
        .split_whitespace()
        .skip_while(|w| *w != "Job")
        .nth(1)
        .expect("a job id")
        .trim_end_matches(':')
        .to_owned();
    assert!(job.starts_with("sim-"), "{out}");
    assert!(
        out.contains(&format!("rehearsal simulate --job {job}")),
        "a job not done says how to see it again: {out}"
    );

    let deadline = Instant::now() + Duration::from_secs(180);
    let shown = loop {
        let json: serde_json::Value = serde_json::from_str(&ok(rehearsal(
            &root,
            &["simulate", "--job", &job, "--json"],
        )))
        .unwrap();
        if json["shown"]["state"] == "done" {
            break json;
        }
        assert!(
            Instant::now() < deadline,
            "the run set did not finish: {json}"
        );
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(shown["shown"]["partial"], false, "{shown}");

    let out = ok(rehearsal(&root, &["simulate", "--job", &job]));
    assert!(out.contains(&format!("Job {job}: done.")), "{out}");
    assert!(out.contains("people/person_send_now"), "{out}");
    assert!(out.contains("of runs"), "{out}");
    let lower = out.to_lowercase();
    for chance in ["chance", "probability", "likely"] {
        assert!(!lower.contains(chance), "`{chance}` in {out}");
    }

    // Not an ask: usage.
    let usage = rehearsal(&root, &["simulate", "maya"]);
    assert_eq!(usage.status.code(), Some(2));
}
