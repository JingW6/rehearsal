//! A real server, the actual CLI and two invented snapshots from an agent.
use serde_json::{Value, json};
use std::fs;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Folder(tempfile::TempDir, Option<Child>);

impl Folder {
    fn cli(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_rehearsal"));
        cmd.env("REHEARSAL_KEYCHAIN", self.0.path().join("keys"))
            .arg("--data")
            .arg(self.0.path().join("data"))
            .args(args)
            .stdin(Stdio::null());
        cmd
    }

    fn run(&self, args: &[&str]) -> String {
        let out = self.cli(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn wait(&self, state: &str, snapshots: u64) -> Value {
        let start = Instant::now();
        loop {
            let v: Value = serde_json::from_str(&self.run(&["watch", "status"])).unwrap();
            if v["state"] == state && v["snapshots"] == snapshots {
                return v;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "waiting for {state} {snapshots}, saw {v}"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn publish(&self, text: &str) {
        let tmp = self.0.path().join("next");
        fs::write(&tmp, text).unwrap();
        fs::rename(&tmp, self.0.path().join("mail.json")).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Some(child) = self.1.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = self.cli(&["down"]).output();
    }
}

#[test]
fn changed_snapshots_reuse_scoped_ingest_and_recover_from_errors() {
    let mut f = Folder(tempfile::tempdir().unwrap(), None);
    f.run(&["scope", "add", "chat"]);
    f.run(&["scope", "allow", "chat", "person", "maya@example.org"]);
    let path = f.0.path().join("mail.json");
    let args = [
        "watch",
        path.to_str().unwrap(),
        "--source",
        "chat",
        "--account",
        "me@example.com",
        "--every",
        "1",
    ];
    f.1 = Some(f.cli(&args).stdout(Stdio::null()).spawn().unwrap());
    f.wait("waiting", 0);
    assert!(!f.cli(&args).output().unwrap().status.success());
    let message = |id: &str, sender: &str, text: &str| {
        json!({"type":"message","native_id":id,"source_ts":format!("2026-12-08T09:0{id}:00Z"),
            "thread_id":"cedar","sender_id":sender,"recipients":{"to":["me@example.com"],"cc":[]},
            "body_text":text})
    };
    let mut page = json!({"source":"chat","account_id":"me@example.com","records":[
        message("1","maya@example.org","I can review the Cedar brief on Friday."),
        message("2","bob@example.net","Unrelated offsite details.")
    ]});
    f.publish(&page.to_string());
    let first = f.wait("watching", 1);
    assert_eq!(first["counts"]["added"], 1);
    assert_eq!(first["counts"]["out_of_scope"], 1);
    f.publish(&page.to_string());
    std::thread::sleep(Duration::from_millis(1250));
    assert_eq!(f.wait("watching", 1), first);

    page["records"].as_array_mut().unwrap().push(message(
        "3",
        "maya@example.org",
        "Friday is full. Send a one-page brief by Thursday.",
    ));
    page["account_id"] = "wrong@example.org".into();
    f.publish(&page.to_string());
    let error = f.wait("error", 1);
    assert!(error["reason"].as_str().unwrap().contains("account"));
    assert!(!error.to_string().contains("Friday"));
    f.run(&["scope", "disable", "chat"]);
    page["account_id"] = "me@example.com".into();
    f.publish(&page.to_string());
    f.wait("paused", 1);
    f.run(&["scope", "enable", "chat"]);
    let second = f.wait("watching", 2);
    assert_eq!(second["counts"]["added"], 1);
    assert_eq!(second["counts"]["unchanged"], 1);
    assert_eq!(second["counts"]["out_of_scope"], 1);
    // Same snapshot, changed rules. Re-evaluate through ingest without a republish.
    f.run(&["scope", "block", "chat", "person", "bob@example.net"]);
    let rescoped = f.wait("watching", 3);
    assert_eq!(rescoped["counts"]["blocked"], 1);
    assert_eq!(rescoped["counts"]["unchanged"], 2);
    f.publish("{");
    let malformed = f.wait("error", 3);
    assert!(malformed["reason"].as_str().unwrap().contains("JSON"));
    f.publish(&page.to_string());
    assert_eq!(f.wait("watching", 3), rescoped);
    f.run(&["watch", "stop"]);
    assert!(f.1.as_mut().unwrap().wait().unwrap().success());
    assert!(f.run(&["watch", "status"]).contains("stopped"));
}
