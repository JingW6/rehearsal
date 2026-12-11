//! The routes of package 2.1 over real HTTP, on a server started in this process: scope
//! shown and changed, a hand-off page in and its ids back, a file added, a sync run.

mod support;

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use ingest::Unwired;
use server::ServerFile;
use support::*;

/// One request with a JSON body.
fn send(
    file: &ServerFile,
    method: &str,
    path: &str,
    body: &serde_json::Value,
) -> (u16, serde_json::Value) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, file.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let body = body.to_string();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}",
        port = file.port,
        token = file.token,
        len = body.len(),
    )
    .unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).unwrap();
    let reply = String::from_utf8_lossy(&reply).into_owned();
    let status = reply.split(' ').nth(1).unwrap().parse().unwrap();
    let (_, text) = reply.split_once("\r\n\r\n").unwrap();
    (
        status,
        serde_json::from_str(text).unwrap_or(serde_json::Value::Null),
    )
}

fn fixture(rel: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sources/tests/fixtures")
        .join(rel)
        .display()
        .to_string()
}

#[test]
fn scope_hand_off_add_and_sync_go_through_the_server() {
    let root = folder("ingest-routes");
    let running = start_with(
        &root,
        vec![server::ingest_routes::routes::<Unwired>()],
        vec![],
    );
    let file = running.info().clone();

    // No sources yet.
    let (code, shown) = get(&file, "/scope");
    assert_eq!(code, 200, "{shown}");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&shown).unwrap()["sources"],
        serde_json::json!([])
    );

    // A hand-off source: added, allowed for Maya, and a block rule.
    for change in [
        serde_json::json!({"action": "add", "source": "chat"}),
        serde_json::json!({"action": "allow", "source": "chat", "on": "person", "value": "maya@example.org"}),
        serde_json::json!({"action": "block", "source": "chat", "on": "channel", "value": "private"}),
    ] {
        let (code, body) = send(&file, "POST", "/scope", &change);
        assert_eq!(code, 200, "{change} → {body}");
    }
    let page = serde_json::json!({
        "source": "chat", "account_id": "me@example.com",
        "cursor": {"position": "page-1", "watermark": "2026-12-08T09:05:00Z"},
        "records": [
            {"type": "message", "native_id": "1", "source_ts": "2026-12-08T09:00:00Z",
             "thread_id": "t", "sender_id": "maya@example.org",
             "recipients": {"to": ["me@example.com"], "cc": []}, "body_text": "Hello."},
            {"type": "message", "native_id": "2", "source_ts": "2026-12-08T09:05:00Z",
             "thread_id": "private", "sender_id": "maya@example.org",
             "recipients": {"to": ["me@example.com"], "cc": []}, "body_text": "Not this."},
        ],
    });
    let (code, done) = send(&file, "POST", "/ingest", &page);
    assert_eq!(code, 200, "{done}");
    assert_eq!(done["stored"][0]["outcome"], "added");
    assert!(
        done["stored"][0]["id"]
            .as_str()
            .is_some_and(|id| id.len() == 64)
    );
    assert_eq!(done["stored"][1]["outcome"], "blocked");
    assert_eq!(done["stored"][1]["id"], serde_json::Value::Null);

    // The cursor the agent gave is shown, for the next page.
    let (_, shown) = get(&file, "/scope");
    let shown: serde_json::Value = serde_json::from_str(&shown).unwrap();
    let chat = &shown["sources"][0];
    assert_eq!(chat["source"], "chat");
    assert_eq!(
        chat["allow"],
        serde_json::json!(["person maya@example.org"])
    );
    assert_eq!(chat["block"], serde_json::json!(["channel private"]));
    assert_eq!(chat["cursor"], "page-1");
    assert_eq!(chat["watermark"], "2026-12-08T09:05:00Z");

    // A malformed page is refused whole.
    let mut bad = page.clone();
    bad["records"][0]["source_ts"] = "yesterday".into();
    let (code, why) = send(&file, "POST", "/ingest", &bad);
    assert_eq!(code, 400, "{why}");
    assert!(why["error"].as_str().unwrap().contains("record 1"));

    // A file.
    let (code, added) = send(
        &file,
        "POST",
        "/add",
        &serde_json::json!({"path": fixture("mail/plain.mbox"), "format": "mbox", "source": "mbox",
                            "me": ["sam@example.com"]}),
    );
    assert_eq!(code, 200, "{added}");
    assert_eq!(added["source_added"], true);
    assert!(added["counts"]["added"].as_u64().unwrap() >= 3, "{added}");

    // A sync: nothing is wired in this package, so it reads nothing and settles.
    let (code, report) = send(&file, "POST", "/sync", &serde_json::json!({}));
    assert_eq!(code, 200, "{report}");
    assert_eq!(report["failed"], serde_json::json!([]));

    // A sensitive source is never read by hand-off.
    send(
        &file,
        "POST",
        "/scope",
        &serde_json::json!({"action": "add", "source": "health", "sensitive": true}),
    );
    let mut health = page.clone();
    health["source"] = "health".into();
    let (code, why) = send(&file, "POST", "/ingest", &health);
    assert_eq!(code, 409, "{why}");
    assert!(why["error"].as_str().unwrap().contains("sensitive"));

    running.stop();
}
