//! Shared by the gateway's tests: a stub model endpoint over real HTTP, fresh data
//! folders, settings and prompts. None of this is crate code. Every name and text here
//! is invented. No test reaches a paid or live endpoint: every endpoint is the stub, on
//! this machine, or a host under `.invalid`, which never resolves.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use gateway::{
    Dialect, EndpointSettings, Gateway, Kind, Price, Prompt, Registry, Settings, SourceSettings,
    Tier,
};
use kernel::nouns::SourceId;
use schemars::JsonSchema;
use serde::Deserialize;
use store::Db;

// ---------------------------------------------------------------------------
// The stub endpoint

/// One request the stub received.
#[derive(Clone, Debug)]
pub struct Hit {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Hit {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).expect("the stub was sent JSON")
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// What the stub answers: a status and a body.
pub type Answer = (u16, String);

/// A model endpoint on 127.0.0.1 that answers with a handler and keeps every request.
pub struct Stub {
    pub url: String,
    hits: Arc<Mutex<Vec<Hit>>>,
}

impl Stub {
    pub fn start(handler: impl Fn(&Hit, usize) -> Answer + Send + Sync + 'static) -> Stub {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let url = format!("http://{}", listener.local_addr().unwrap());
        let hits: Arc<Mutex<Vec<Hit>>> = Arc::default();
        let handler = Arc::new(handler);
        let kept = hits.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let handler = handler.clone();
                let kept = kept.clone();
                thread::spawn(move || serve(stream, &*handler, &kept));
            }
        });
        Stub { url, hits }
    }

    /// Every request so far.
    pub fn hits(&self) -> Vec<Hit> {
        self.hits.lock().unwrap().clone()
    }

    pub fn count(&self) -> usize {
        self.hits.lock().unwrap().len()
    }
}

fn serve(stream: TcpStream, handler: &dyn Fn(&Hit, usize) -> Answer, kept: &Mutex<Vec<Hit>>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();
    let mut headers = Vec::new();
    let mut length = 0;
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).unwrap();
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let (k, v) = (k.trim().to_owned(), v.trim().to_owned());
            if k.eq_ignore_ascii_case("content-length") {
                length = v.parse().unwrap();
            }
            headers.push((k, v));
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let hit = Hit {
        method,
        path,
        headers,
        body: String::from_utf8(body).unwrap(),
    };
    let n = {
        let mut kept = kept.lock().unwrap();
        kept.push(hit.clone());
        kept.len()
    };
    let (status, body) = handler(&hit, n);
    let mut stream = stream;
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

/// A Messages API reply: the text, the stop reason and the tokens used.
pub fn hosted_reply(text: &str, stop_reason: &str, output_tokens: u64) -> Answer {
    let body = serde_json::json!({
        "id": "msg_stub",
        "type": "message",
        "role": "assistant",
        "model": "stub",
        "content": [
            {"type": "thinking", "thinking": "", "signature": "x"},
            {"type": "text", "text": text}
        ],
        "stop_reason": stop_reason,
        "usage": {"input_tokens": 0, "output_tokens": output_tokens}
    });
    (200, body.to_string())
}

/// A chat-completions reply, as a local model server gives it.
pub fn local_reply(text: &str, finish_reason: &str) -> Answer {
    let body = serde_json::json!({
        "id": "chatcmpl-stub",
        "object": "chat.completion",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": finish_reason}],
        "usage": {"prompt_tokens": 0, "completion_tokens": 0}
    });
    (200, body.to_string())
}

// ---------------------------------------------------------------------------
// Data folders

/// A new, empty folder under the target's scratch space, unique to this process and call.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("gateway")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

pub fn fresh(name: &str) -> Arc<Db> {
    Arc::new(Db::create(&scratch(name)).expect("a new data folder"))
}

// ---------------------------------------------------------------------------
// Settings and prompts

/// Dollars per million tokens, for prices in tests.
pub fn per_mtok(input: f64, output: f64) -> Price {
    Price { input, output }
}

/// An endpoint at `url` that maps every tier to a model named after the tier.
pub fn endpoint(dialect: Dialect, url: &str) -> EndpointSettings {
    let models: BTreeMap<Tier, String> = [Tier::Small, Tier::Mid, Tier::Strong]
        .into_iter()
        .map(|t| (t, format!("{t:?}-model").to_lowercase()))
        .collect();
    let prices = models
        .values()
        .map(|m| (m.clone(), per_mtok(0.0, 0.0)))
        .collect();
    EndpointSettings {
        dialect,
        url: url.to_owned(),
        key_env: None,
        approved_for_work: false,
        models,
        prices,
        batch_percent: None,
        batch_poll_ms: 10,
        timeout_secs: 10,
    }
}

/// Settings with one hosted endpoint, `main`, used for everything and approved for work.
pub fn one_endpoint(url: &str) -> Settings {
    let mut main = endpoint(Dialect::Hosted, url);
    main.approved_for_work = true;
    Settings {
        endpoints: [("main".to_owned(), main)].into(),
        sources: BTreeMap::new(),
        personal: "main".into(),
        work: None,
        budget: 100.0,
        check_every: None,
    }
}

pub fn source(work: bool, endpoint: Option<&str>) -> SourceSettings {
    SourceSettings {
        work,
        endpoint: endpoint.map(str::to_owned),
    }
}

pub fn sid(s: &str) -> SourceId {
    SourceId::new(s)
}

pub fn prompt(name: &str, version: u32, kind: Kind, tier: Tier, instructions: &str) -> Prompt {
    Prompt {
        name: name.into(),
        version,
        kind,
        tier,
        max_tokens: 100,
        instructions: instructions.into(),
    }
}

/// A registry with one prompt of each kind the tests use, each pinned at version 1.
pub fn registry() -> Registry {
    let mut r = Registry::default();
    for p in [
        prompt(
            "persona",
            1,
            Kind::Persona,
            Tier::Small,
            "Say what this person would say next.",
        ),
        prompt(
            "extract",
            1,
            Kind::Extraction,
            Tier::Small,
            "List what the message says about its sender.",
        ),
        prompt(
            "card",
            1,
            Kind::Writing,
            Tier::Strong,
            "Write a short card from these notes.",
        ),
    ] {
        let name = p.name.clone();
        r.add(p).unwrap();
        r.pin(&name, 1).unwrap();
    }
    r
}

pub fn open(db: &Arc<Db>, settings: Settings) -> Gateway {
    Gateway::open(db.clone(), settings, registry()).expect("the gateway opens")
}

/// The typed reply most tests ask for.
#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
pub struct Said {
    pub says: String,
}

pub fn said(text: &str) -> String {
    serde_json::json!({ "says": text }).to_string()
}

pub fn wait() {
    thread::sleep(Duration::from_millis(40));
}
