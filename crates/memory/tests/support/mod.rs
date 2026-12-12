//! Shared by the memory tests: fresh data folders, invented episodes and outcomes, ledger
//! rows, and a model port that answers from stored responses. None of this is crate code.
//! Every name and text here is invented. No test reaches a model: the only endpoint is the
//! stub below, which reads `tests/fixtures/`.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use gateway::{Dialect, EndpointSettings, Gateway, Port, Price, Registry, Settings, Tier};
use kernel::api::{Call, LogId, ModelError, ModelPort, Reply, Row, Store};
use kernel::engine::Frame;
use kernel::ledger::{
    Correction, Forecast, Origin as ForecastOrigin, Resolution, Resolved, SettledBy, SetupKey,
};
use kernel::nouns::{
    EntityId, EventId, ForecastId, QuestionTemplateId, SourceId, Span, Time, Value,
};
use kernel::questions::{AnswerShape, Controller, Distribution, Question};
use memory::{Claim, Episode, Line, Outcome};
use store::Db;

pub const MAYA: &str = "person/maya";
pub const ODILE: &str = "person/odile";
pub const TOMAS: &str = "person/tomas";
pub const IKE: &str = "person/ike";
pub const RUNA: &str = "person/runa";

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

pub fn days(n: i64) -> Span {
    Span(n * 86_400)
}

pub fn hours(n: i64) -> Span {
    Span(n * 3_600)
}

pub fn e(id: &str) -> EntityId {
    EntityId::new(id)
}

pub fn r(id: &str) -> EventId {
    EventId::new(id)
}

/// A new, empty folder under the target's scratch space, unique to this process and call.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("memory")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A data folder holding an empty database, copied from one made once per test binary.
pub fn folder(name: &str) -> Db {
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
    Db::open(&root).expect("the copied data folder opens")
}

pub fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel)
}

// ---------------------------------------------------------------------------
// Episodes, claims and outcomes

/// One record of an episode, from the `mail` source.
pub fn line(record: &str, at: Time, from: &str, text: &str) -> Line {
    Line {
        record: r(record),
        source: SourceId::new("mail"),
        at,
        from: from.to_owned(),
        text: text.to_owned(),
    }
}

pub fn episode(
    id: &str,
    thread: &str,
    about: &[&str],
    lines: Vec<Line>,
    importance: f64,
) -> Episode {
    Episode {
        id: id.to_owned(),
        thread: thread.to_owned(),
        about: about.iter().map(|a| e(a)).collect(),
        lines,
        importance,
    }
}

/// An episode of one record from `who`, alone in its thread.
pub fn note(id: &str, thread: &str, who: &str, at: Time, text: &str) -> Episode {
    episode(id, thread, &[who], vec![line(id, at, who, text)], 0.3)
}

pub fn claim(about: &str, situation: &str, behaviour: &str) -> Claim {
    Claim {
        about: e(about),
        situation: situation.to_owned(),
        behaviour: behaviour.to_owned(),
    }
}

/// A settled forecast about `record` in `thread`: what the belief expects happened
/// (`observed` 1) or not (0), against the probability the forecast gave it.
pub fn outcome(record: &str, thread: &str, at: Time, observed: f64, stated: f64) -> Outcome {
    Outcome {
        forecast: ForecastId::new(format!("fc-{record}")),
        row: format!("row-{record}"),
        record: r(record),
        thread: thread.to_owned(),
        at,
        observed,
        stated,
        situation: Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Ledger rows

pub fn yes_no(yes: f64) -> Distribution {
    Distribution::Outcomes(BTreeMap::from([
        ("yes".into(), yes),
        ("no".into(), 1.0 - yes),
    ]))
}

/// A yes-or-no forecast about `subject`, opened at `opened`, giving `yes` to "yes".
pub fn forecast(subject: &str, opened: Time, yes: f64) -> Forecast {
    let template = QuestionTemplateId::new("people/reply-v1");
    let question = Question {
        template: template.clone(),
        subject: e(subject),
        opened,
        due: opened.plus(hours(4)),
        answer: AnswerShape::Outcomes(vec!["yes".into(), "no".into()]),
        settle: None,
        observer: Some("test".into()),
        void_if: Vec::new(),
        controlled_by: Controller::Others,
        grace: days(7),
        carriers: Vec::new(),
        stimulus: None,
        conversation: Vec::new(),
    };
    let frame = Frame {
        as_of: opened,
        recorded_at: opened,
        horizon: opened.plus(hours(4)),
        seed: 1,
        setup: SetupKey {
            template,
            observer: None,
            behaviours: Vec::new(),
            model: None,
            prompts: None,
        },
    };
    Forecast::new(question, frame, yes_no(yes), ForecastOrigin::Shadow, opened)
}

pub fn resolution(f: &Forecast, found: &str, at: Time) -> Resolution {
    let mut r = Resolution {
        id: String::new(),
        forecast: f.id.clone(),
        found: Resolved::Value(Value::Text(found.into())),
        by: SettledBy::Rule,
        cites: Vec::new(),
        as_of: at,
        recorded_at: at,
    };
    r.id = kernel::ledger::digest(&r);
    r
}

pub fn correction(f: &Forecast, replaces: &str, found: &str, at: Time) -> Correction {
    let mut c = Correction {
        id: String::new(),
        forecast: f.id.clone(),
        replaces: replaces.to_owned(),
        found: Resolved::Value(Value::Text(found.into())),
        by: SettledBy::Rule,
        cites: Vec::new(),
        as_of: at,
        recorded_at: at,
    };
    c.id = kernel::ledger::digest(&c);
    c
}

pub fn ledger(db: &Db, at: Time, rows: Vec<Row>) {
    db.append(LogId::Ledger, at, &rows, None)
        .expect("ledger rows append");
}

// ---------------------------------------------------------------------------
// A model that answers from stored responses

/// Answers each call with the stored response whose key (a record id) the prompt holds,
/// and keeps every call it was sent. A call with no stored response fails.
#[derive(Clone, Default)]
pub struct Stored {
    replies: Arc<BTreeMap<String, String>>,
    pub calls: Arc<Mutex<Vec<Call>>>,
}

impl Stored {
    /// Responses from `tests/fixtures/extract/<name>.json`: an object from a record id to
    /// the reply the model gave for the episode holding it.
    pub fn from_fixture(name: &str) -> Stored {
        let text = fs::read_to_string(fixture(&format!("extract/{name}.json"))).unwrap();
        let map: BTreeMap<String, serde_json::Value> = serde_json::from_str(&text).unwrap();
        Stored {
            replies: Arc::new(map.into_iter().map(|(k, v)| (k, v.to_string())).collect()),
            calls: Arc::default(),
        }
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }
}

impl ModelPort for Stored {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        self.calls.lock().unwrap().push(call.clone());
        let found = self
            .replies
            .iter()
            .find(|(key, _)| call.prompt.contains(&format!("record=\"{key}\"")));
        match found {
            Some((_, text)) => Ok(Reply {
                text: text.clone(),
                finish_reason: "end_turn".into(),
            }),
            None => Err(ModelError("no stored response".into())),
        }
    }
}

/// The gateway over one stub endpoint, `main`, approved for work, with the extraction
/// prompt registered and pinned.
pub fn gateway(db: Arc<Db>, model: Stored) -> Gateway {
    let models: BTreeMap<Tier, String> = [Tier::Small, Tier::Mid, Tier::Strong]
        .into_iter()
        .map(|t| (t, format!("{t:?}-model").to_lowercase()))
        .collect();
    let prices = models
        .values()
        .map(|m| {
            (
                m.clone(),
                Price {
                    input: 0.0,
                    output: 0.0,
                },
            )
        })
        .collect();
    let main = EndpointSettings {
        dialect: Dialect::Hosted,
        url: "http://stub.invalid".into(),
        key_env: None,
        approved_for_work: true,
        models,
        prices,
        batch_percent: None,
        batch_poll_ms: 10,
        timeout_secs: 10,
    };
    let settings = Settings {
        endpoints: [("main".to_owned(), main)].into(),
        sources: BTreeMap::new(),
        personal: "main".into(),
        work: None,
        budget: 100.0,
        check_every: None,
    };
    let mut registry = Registry::default();
    let prompt = memory::extraction_prompt();
    let name = prompt.name.clone();
    let version = prompt.version;
    registry.add(prompt).unwrap();
    registry.pin(&name, version).unwrap();
    let endpoints: BTreeMap<String, Arc<dyn gateway::Endpoint>> = [(
        "main".to_owned(),
        Arc::new(Port(model)) as Arc<dyn gateway::Endpoint>,
    )]
    .into();
    Gateway::with_endpoints(db, settings, registry, endpoints).expect("the gateway opens")
}

/// Every byte of the database file and its snapshots.
pub fn bytes_on_disk(db: &Db) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = vec![db.db_path()];
    files.extend(db.snapshots().unwrap());
    files
        .into_iter()
        .map(|p| {
            let b = fs::read(&p).unwrap();
            (p, b)
        })
        .collect()
}

pub fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}
