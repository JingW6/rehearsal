//! End to end, with the real `rehearsal` binary: `add <file>`, `scope`, `ingest --stdin`
//! and `sync`, each through the server it starts, and the sync job on its schedule.
//!
//! Every test runs on its own data folder and stops its server through `rehearsal down`,
//! even when it fails.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-records")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn rehearsal(root: &Path, args: &[&str], stdin: Option<&str>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
        .arg("--data")
        .arg(root)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary runs");
    if let Some(text) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(out: Output) -> String {
    assert!(out.status.success(), "{}", text(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Stops the server on this folder when the test ends, pass or fail.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = rehearsal(&self.0, &["down"], None);
    }
}

fn fixture(rel: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sources/tests/fixtures")
        .join(rel)
        .display()
        .to_string()
}

#[test]
fn add_scope_ingest_and_sync_from_the_command_line() {
    let folder = Folder(scratch("records"));
    let root = folder.0.clone();

    // A file: the server is started for it, and the source is added.
    let out = ok(rehearsal(
        &root,
        &[
            "add",
            &fixture("mail/plain.mbox"),
            "--me",
            "sam@example.com",
        ],
        None,
    ));
    assert!(out.contains("mbox: 3 added"), "{out}");
    assert!(out.contains("Added source mbox"), "{out}");
    // The same file again adds nothing.
    let out = ok(rehearsal(
        &root,
        &["add", &fixture("mail/plain.mbox")],
        None,
    ));
    assert!(out.contains("mbox: 0 added, 0 linked"), "{out}");
    // A file whose importer its name does not say is refused with how to say it.
    let unsure = rehearsal(&root, &["add", &fixture("chat/whatsapp-ios.txt")], None);
    assert_eq!(unsure.status.code(), Some(2), "{}", text(&unsure));
    assert!(text(&unsure).contains("--as"), "{}", text(&unsure));

    // A hand-off source, scoped to Maya, then a page handed in on standard input.
    ok(rehearsal(&root, &["scope", "add", "chat"], None));
    ok(rehearsal(
        &root,
        &["scope", "allow", "chat", "person", "maya@example.org"],
        None,
    ));
    let out = ok(rehearsal(
        &root,
        &["scope", "block", "chat", "channel", "private"],
        None,
    ));
    assert!(out.contains("never read: channel private"), "{out}");
    let page = serde_json::json!({
        "source": "chat", "account_id": "me@example.com",
        "records": [
            {"type": "message", "native_id": "1", "source_ts": "2026-12-08T09:00:00Z",
             "thread_id": "t", "sender_id": "maya@example.org",
             "recipients": {"to": ["me@example.com"], "cc": []}, "body_text": "Hello."},
            {"type": "message", "native_id": "2", "source_ts": "2026-12-08T09:01:00Z",
             "thread_id": "t", "sender_id": "bob@example.net",
             "recipients": {"to": ["me@example.com"], "cc": []}, "body_text": "Not Maya."},
        ],
    })
    .to_string();
    let out = ok(rehearsal(&root, &["ingest", "--stdin"], Some(&page)));
    let done: serde_json::Value = serde_json::from_str(&out).unwrap();
    let id = done["stored"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(done["stored"][0]["outcome"], "added");
    assert_eq!(done["stored"][1]["outcome"], "out_of_scope");
    assert_eq!(done["stored"][1]["id"], serde_json::Value::Null);
    // Sent again: the same id, and nothing new.
    let again: serde_json::Value =
        serde_json::from_str(&ok(rehearsal(&root, &["ingest", "--stdin"], Some(&page)))).unwrap();
    assert_eq!(again["stored"][0]["id"], id.as_str());
    assert_eq!(again["stored"][0]["outcome"], "unchanged");

    // Scope as JSON, for the agent's get_scope.
    let shown: serde_json::Value =
        serde_json::from_str(&ok(rehearsal(&root, &["scope", "--json"], None))).unwrap();
    let names: Vec<&str> = shown["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["source"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["chat", "mbox"]);
    assert_eq!(shown["sources"][1]["allow"], serde_json::json!(["all"]));

    // A sync: nothing reads by itself in this package, so it settles and says so.
    let out = ok(rehearsal(&root, &["sync"], None));
    assert!(out.contains("settled"), "{out}");

    // The sync job is on the schedule.
    let status = ok(rehearsal(&root, &["status"], None));
    assert!(
        status
            .lines()
            .any(|l| l.contains("sync") && l.contains("30m")),
        "{status}"
    );
}

#[test]
fn a_bad_page_is_refused_and_says_which_record() {
    let folder = Folder(scratch("bad-page"));
    let root = folder.0.clone();
    ok(rehearsal(&root, &["scope", "add", "chat"], None));
    let page = serde_json::json!({
        "source": "chat",
        "records": [{"type": "message", "native_id": "1", "source_ts": "yesterday"}],
    })
    .to_string();
    let out = rehearsal(&root, &["ingest", "--stdin"], Some(&page));
    assert!(!out.status.success());
    assert!(text(&out).contains("record 1"), "{}", text(&out));
    let shown = ok(rehearsal(&root, &["scope"], None));
    assert!(shown.contains("chat: on"), "{shown}");
    assert!(shown.contains("not read yet"), "{shown}");
}
