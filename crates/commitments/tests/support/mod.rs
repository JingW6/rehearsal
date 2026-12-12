//! Shared by the commitments tests: fresh data folders, invented messages in the
//! envelope's fields, a model port that answers extraction and judge calls from stored
//! replies, and a source whose first 50 items were already answered. None of this is
//! crate code, and every name and text here is invented. No test reaches a model.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use commitments::extract::{
    EXTRACT, Extraction, Extractor, Failed, FoundKind, Listed, NoPeople, extraction_prompt,
};
use commitments::records::Record;
use commitments::{Commitments, Found};
use gateway::{
    Dialect, Endpoint, EndpointSettings, Gateway, Port, Price, Registry, Settings, Tier,
};
use kernel::api::{Call, Cursor, LogId, ModelError, ModelPort, Reply, Row, Store};
use kernel::nouns::{Event, EventId, EventType, SourceId, Span, Time, Value};
use store::Db;

pub const YOU: &str = "me@example.com";
pub const MAYA: &str = "maya@example.org";
pub const DAN: &str = "dan@example.org";
pub const MAIL: &str = "mail";

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

pub fn days(n: i64) -> Span {
    Span(n * 86_400)
}

pub fn hours(n: i64) -> Span {
    Span(n * 3_600)
}

/// Monday 5 January 2026, 09:00 UTC.
pub fn start() -> Time {
    t("2026-01-05T09:00:00Z")
}

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("commitments")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A data folder, removed when dropped.
pub struct Folder {
    pub db: Arc<Db>,
    root: PathBuf,
}

impl Folder {
    /// A new, empty data folder.
    pub fn new(name: &str) -> Folder {
        let root = scratch(name);
        Folder {
            db: Arc::new(Db::create(&root).expect("a new data folder")),
            root,
        }
    }

    /// A copy of a data folder made once per test binary.
    fn copy_of(template: &[u8], name: &str) -> Folder {
        let root = scratch(name);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join(store::folder::DB_FILE), template).unwrap();
        Folder {
            db: Arc::new(Db::open(&root).expect("the copied data folder opens")),
            root,
        }
    }

    /// This folder, for a test that writes many times. It is scratch, so it keeps its
    /// journal in memory and skips the disk flush; nothing these tests check is about
    /// durability.
    pub fn fast(self) -> Folder {
        self.db
            .read_sql(|c| {
                c.pragma_update(None, "synchronous", "OFF")?;
                c.pragma_update(None, "journal_mode", "MEMORY")?;
                c.pragma_update(None, "secure_delete", "OFF")
            })
            .unwrap();
        self
    }

    /// A data folder whose source `mail` already has 50 items, 10 of them confirmed by
    /// you, so its new items can show as open. Those 50 ended long before `start()`.
    pub fn graduated(name: &str) -> Folder {
        // The template is kept in memory, so no folder outlives the test binary.
        static TEMPLATE: OnceLock<Vec<u8>> = OnceLock::new();
        let template = TEMPLATE.get_or_init(|| {
            let root = scratch("graduated-template");
            let db = Db::create(&root).expect("a template data folder");
            graduate(&db, MAIL, start().plus(days(-120)));
            drop(db);
            let bytes = fs::read(root.join(store::folder::DB_FILE)).unwrap();
            let _ = fs::remove_dir_all(&root);
            bytes
        });
        Folder::copy_of(template, name)
    }

    pub fn commitments(&self) -> Commitments<'_> {
        Commitments::open(&self.db).expect("the tables are made")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl std::ops::Deref for Folder {
    type Target = Db;
    fn deref(&self) -> &Db {
        &self.db
    }
}

/// Finds one promise of Dan's in each record it is given.
struct Seeds;

impl Extractor for Seeds {
    fn extract(&self, _: &Record, _: &[Listed]) -> Result<Extraction, Failed> {
        Ok(Extraction {
            found: vec![promise(
                "I'll file the note.",
                "file the note",
                "author",
                "recipient",
                None,
                0.9,
            )],
            label: String::new(),
        })
    }
}

/// Give `source` its first 50 items, all in "maybe", and confirm 10 of them; then let
/// every one end, 60 days on.
pub fn graduate(db: &Db, source: &str, at: Time) {
    let c = Commitments::open(db).unwrap();
    for i in 0..50 {
        let at = at.plus(hours(i));
        let e = message(
            &format!("{source}-seed-{i}"),
            at,
            source,
            DAN,
            &[YOU],
            &format!("seed-{i}"),
            "An invented note.",
        );
        put(db, &e, at);
    }
    let read = c.extract(&Seeds, &NoPeople, at.plus(days(3))).unwrap();
    assert_eq!(read.items, 50);
    let items = c.all().unwrap();
    for item in items.iter().take(10) {
        c.confirm(&item.id, None, &NoPeople, at.plus(days(3)))
            .unwrap();
    }
    c.review(None, at.plus(days(60))).unwrap();
    assert!(c.all().unwrap().iter().all(|i| !i.state.live()));
}

// ---------------------------------------------------------------------------
// Messages

pub fn seen_via(source: &str, id: &str) -> Value {
    Value::Text(
        serde_json::json!([{"source": source, "account_id": "acct-1", "native_id": id}])
            .to_string(),
    )
}

/// A message `from` sent to `to` through `source`, in `thread`. From `YOU` it is your
/// own.
pub fn message(
    id: &str,
    at: Time,
    source: &str,
    from: &str,
    to: &[&str],
    thread: &str,
    body: &str,
) -> Event {
    let fields = BTreeMap::from([
        ("is_from_self".to_owned(), Value::Bool(from == YOU)),
        ("sender_id".to_owned(), Value::Text(from.into())),
        (
            "recipients".to_owned(),
            Value::Text(serde_json::json!({"to": to, "cc": []}).to_string()),
        ),
        ("seen_via".to_owned(), seen_via(source, id)),
        ("thread_id".to_owned(), Value::Text(thread.into())),
        ("body_text".to_owned(), Value::Text(body.into())),
    ]);
    Event {
        id: EventId::new(id),
        kind: EventType::new("message"),
        at,
        recorded_at: at,
        entities: Vec::new(),
        fields,
        content_key: Some(format!("key:{id}")),
        supersedes: None,
        deleted: false,
        erased: false,
    }
}

pub fn cursor(source: &str, watermark: Time) -> Cursor {
    Cursor {
        source: SourceId::new(source),
        position: watermark.to_string(),
        watermark,
    }
}

/// Store a record as a sync would, at `now`, with no cursor.
pub fn put(db: &Db, e: &Event, now: Time) {
    let mut e = e.clone();
    e.recorded_at = now;
    db.append(LogId::Observed, now, &[Row::Event(e)], None)
        .expect("the record is stored");
}

/// A source read to `watermark` at `now`, with nothing new in it.
pub fn read_to(db: &Db, source: &str, watermark: Time, now: Time) {
    db.append(LogId::Observed, now, &[], Some(&cursor(source, watermark)))
        .expect("the cursor is stored");
}

/// A stored record as commitments reads it.
pub fn record_of(db: &Db, id: &EventId) -> Record {
    let (seq, event) = db
        .read_sql(|c| {
            c.query_row(
                "SELECT seq, fields, type, at, recorded_at FROM observed WHERE id = ?1",
                [id.as_str()],
                |r| {
                    let fields: String = r.get(1)?;
                    Ok((
                        r.get::<_, i64>(0)?,
                        Event {
                            id: id.clone(),
                            kind: EventType::new(r.get::<_, String>(2)?),
                            at: Time(r.get(3)?),
                            recorded_at: Time(r.get(4)?),
                            entities: Vec::new(),
                            fields: serde_json::from_str(&fields).unwrap(),
                            content_key: None,
                            supersedes: None,
                            deleted: false,
                            erased: false,
                        },
                    ))
                },
            )
        })
        .expect("the record is stored");
    Record::of(seq, event)
}

/// One promise as the model would report it.
pub fn promise(
    sentence: &str,
    what: &str,
    owner: &str,
    to: &str,
    due: Option<&str>,
    confidence: f64,
) -> Found {
    Found {
        sentence: sentence.into(),
        what: what.into(),
        owner: owner.into(),
        to: to.into(),
        due: due.map(str::to_owned),
        kind: FoundKind::Other,
        confidence,
        same_as: None,
    }
}

/// The model's reply listing these promises.
pub fn listing(found: &[Found]) -> String {
    serde_json::json!({ "promises": found }).to_string()
}

// ---------------------------------------------------------------------------
// The model

/// Answers extraction calls with the reply stored for the record extracted, and judge
/// calls with the outcome stored for the later record read (the first record in each
/// prompt). Keeps every call. A call with nothing stored fails.
#[derive(Clone, Default)]
pub struct Stored {
    pub listings: Arc<Mutex<BTreeMap<String, String>>>,
    pub outcomes: Arc<Mutex<BTreeMap<String, String>>>,
    pub calls: Arc<Mutex<Vec<Call>>>,
}

impl Stored {
    /// What extraction finds in `record`.
    pub fn finds(&self, record: &str, found: &[Found]) {
        self.listings
            .lock()
            .unwrap()
            .insert(record.to_owned(), listing(found));
    }

    /// What the judge reads in `record`, for any item.
    pub fn judges(&self, record: &str, outcome: &str) {
        self.outcomes
            .lock()
            .unwrap()
            .insert(record.to_owned(), outcome.to_owned());
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    pub fn judge_calls(&self) -> usize {
        self.calls()
            .iter()
            .filter(|c| !c.prompt_set.contains(EXTRACT))
            .count()
    }
}

pub fn first_record(prompt: &str) -> Option<&str> {
    let from = prompt.find("record=\"")? + "record=\"".len();
    let len = prompt[from..].find('"')?;
    Some(&prompt[from..from + len])
}

impl ModelPort for Stored {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        self.calls.lock().unwrap().push(call.clone());
        let record = first_record(&call.prompt).ok_or_else(|| ModelError("no record".into()))?;
        let text = if call.prompt_set.contains(EXTRACT) {
            self.listings.lock().unwrap().get(record).cloned()
        } else {
            // The judge reads a record for one item: "<record>~<item>".
            let id = record.split('~').next().unwrap_or(record);
            self.outcomes
                .lock()
                .unwrap()
                .get(id)
                .map(|o| format!("{{\"outcome\":\"{o}\"}}"))
        };
        text.map(|text| Reply {
            text,
            finish_reason: "end_turn".into(),
        })
        .ok_or_else(|| ModelError("no stored reply for this call".into()))
    }
}

/// The gateway over the data folder, its one endpoint the stored replies, with the
/// extraction prompt and the kept rubric's judge prompt pinned.
pub fn gateway(db: Arc<Db>, model: &Stored) -> Gateway {
    let models: BTreeMap<Tier, String> = [Tier::Small, Tier::Mid, Tier::Strong]
        .into_iter()
        .map(|t| (t, format!("{}-model", t.name())))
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
        url: "http://stored.invalid".into(),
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
    let prompt = extraction_prompt();
    let (name, version) = (prompt.name.clone(), prompt.version);
    registry.add(prompt).unwrap();
    registry.pin(&name, version).unwrap();
    judge::rubric::register(&mut registry, &[commitments::kept::rubric()])
        .expect("the judge prompt registers");
    let endpoints: BTreeMap<String, Arc<dyn Endpoint>> = [(
        "main".to_owned(),
        Arc::new(Port(model.clone())) as Arc<dyn Endpoint>,
    )]
    .into();
    Gateway::with_endpoints(db, settings, registry, endpoints).expect("the gateway opens")
}
