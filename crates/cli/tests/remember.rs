//! Issue #56, end to end with the real `rehearsal` binary: records imported through the
//! app's own scoring hooks reach memory when the server's `remember` job runs, through
//! the job registry. The app has no model gateway yet, so each episode is stored verbatim
//! and its extraction waits.
//!
//! The data folder holds the invented pack and people of the server's fixtures. The
//! server is stopped through `rehearsal down`, even when the test fails.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ingest::AddFile;
use kernel::nouns::{Entity, EntityId, KindId, SourceId, Time};
use sources::files::{Format, Options};
use store::Db;

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-remember")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../server/tests/fixtures")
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
    text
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

fn now() -> Time {
    Time(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64,
    )
}

fn count(db: &Db, sql: &str) -> i64 {
    db.read_sql(|c| c.query_row(sql, [], |r| r.get(0))).unwrap()
}

#[test]
fn records_added_through_the_app_reach_memory_when_the_remember_job_runs() {
    let folder = Folder(scratch("remember"));
    let root = folder.0.clone();

    // The invented pack and people, and your mail to them, imported as `add` imports it,
    // with the app's own scoring hooks.
    let db = Db::create(&root).unwrap();
    copy_dir(&fixtures().join("packs/fx"), &root.join("packs/fx"));
    let at = Time::parse("2026-12-01T09:00:00Z").unwrap();
    for kind in server::wire::packs(&root).unwrap()[0].schema.kinds.values() {
        db.put_kind(kind, at).unwrap();
    }
    for (id, email) in [("maya", "maya@example.org"), ("dan", "dan@example.org")] {
        db.put_entity(
            &Entity {
                id: EntityId::new(id),
                kind: KindId::new("fx/person"),
                keys: BTreeMap::from([("email".to_owned(), email.into())]),
                stated: BTreeMap::new(),
            },
            at,
        )
        .unwrap();
    }
    let added = ingest::add_file(
        &db,
        &AddFile {
            path: fixtures().join("mail/first.mbox"),
            format: Format::Mbox,
            options: Options {
                me: vec!["sam@example.com".into()],
                ..Options::default()
            },
            source: SourceId::new("mail"),
        },
        &*server::wire::hooks::<server::wire::Played>(&db),
        now(),
    )
    .unwrap();
    assert_eq!(added.counts.added, 2);
    assert_eq!(count(&db, "SELECT count(*) FROM forecasts"), 2);
    drop(db);

    // The server starts, and runs its jobs: `remember` and `settle-beliefs` are on the
    // schedule. (`status` lists jobs by name; the order they run in is the server's test.)
    ok(rehearsal(&root, &["up"]));
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        let status = ok(rehearsal(&root, &["status"]));
        let ran = |name: &str| {
            status
                .lines()
                .any(|l| l.trim_start().starts_with(&format!("{name}  ")) && l.contains("last run"))
        };
        if ran("remember") && ran("settle-beliefs") {
            break status;
        }
        assert!(Instant::now() < deadline, "the jobs did not run:\n{status}");
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(!status.contains("Paused"), "{status}");
    ok(rehearsal(&root, &["down"]));

    // Both ran without an error; the thread is in memory, verbatim, once; nothing was
    // extracted, for there is no model; no forecast cites a belief, for the app's engine
    // reads none.
    let db = Db::open(&root).unwrap();
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM schedule_errors WHERE name IN ('remember', 'settle-beliefs')"
        ),
        0
    );
    assert_eq!(count(&db, "SELECT count(*) FROM memory_episodes"), 1);
    assert_eq!(count(&db, "SELECT count(*) FROM memory_lines"), 2);
    assert_eq!(count(&db, "SELECT count(*) FROM memory_claims"), 0);
    assert_eq!(count(&db, "SELECT count(*) FROM memory_citations"), 0);
    assert_eq!(
        count(
            &db,
            "SELECT count(*) FROM remember_episodes WHERE state = 'stored'"
        ),
        1
    );
}
