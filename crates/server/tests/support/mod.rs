//! Shared by the server crate's tests: fresh data folders, servers started in this
//! process, and raw HTTP so a test can send any header. None of this is crate code.
#![allow(dead_code)]

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use kernel::nouns::Time;
use schedule::{JobModule, ManualClock};
use server::{Bind, Options, RouteModule, Running, ServerFile};
use store::Db;

pub const VERSION: &str = "0.1.0-test";

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

/// A new, empty folder under the target's scratch space, unique to this process and call.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("server")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A data folder holding an empty database, copied from one made once per test binary.
pub fn folder(name: &str) -> PathBuf {
    static TEMPLATE: OnceLock<PathBuf> = OnceLock::new();
    let template = TEMPLATE.get_or_init(|| {
        let root = scratch("template");
        drop(Db::create(&root).expect("a template data folder"));
        root
    });
    let root = scratch(name);
    fs::create_dir_all(&root).unwrap();
    fs::copy(
        template.join(store::folder::DB_FILE),
        root.join(store::folder::DB_FILE),
    )
    .unwrap();
    root
}

/// Options for a server in this process: no scheduled jobs unless given, a clock that
/// moves only when told, and a short tick.
pub fn options(root: &Path, clock: &Arc<ManualClock>) -> Options {
    Options::new(root, VERSION)
        .clock(clock.clone())
        .tick(Duration::from_millis(20))
}

pub fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(t("2026-12-01T09:00:00Z")))
}

/// Bind and publish, or fail the test.
pub fn start(options: Options) -> Running {
    match server::bind(options).expect("the server starts") {
        Bind::Bound(bound) => bound.publish().expect("the server publishes"),
        Bind::Held => panic!("the folder lock is held"),
    }
}

pub fn start_with(root: &Path, routes: Vec<RouteModule>, jobs: Vec<JobModule>) -> Running {
    let mut routes_all = vec![server::core_routes()];
    routes_all.extend(routes);
    start(options(root, &clock()).routes(routes_all).jobs(jobs))
}

/// One HTTP request with exactly these headers. Returns the status and the body.
pub fn raw(port: u16, request_line: &str, headers: &[(&str, String)]) -> (u16, String) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut text = format!("{request_line} HTTP/1.1\r\n");
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str("Content-Length: 0\r\nConnection: close\r\n\r\n");
    stream.write_all(text.as_bytes()).unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).unwrap();
    let reply = String::from_utf8_lossy(&reply).into_owned();
    let status = reply
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("no status line in {reply:?}"));
    let body = reply
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_owned())
        .unwrap_or_default();
    (status, body)
}

/// The headers a well-behaved local client sends.
pub fn good(file: &ServerFile) -> Vec<(&'static str, String)> {
    vec![
        ("Host", format!("127.0.0.1:{}", file.port)),
        ("Authorization", format!("Bearer {}", file.token)),
    ]
}

pub fn get(file: &ServerFile, path: &str) -> (u16, String) {
    raw(file.port, &format!("GET {path}"), &good(file))
}

/// The server's status, as JSON.
pub fn status(file: &ServerFile) -> serde_json::Value {
    let (code, body) = get(file, "/status");
    assert_eq!(code, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

/// Wait until `ok` holds, or fail after five seconds.
pub fn eventually(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ok() {
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}
