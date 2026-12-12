//! Shared by the store's tests: fresh data folders, invented rows of every type, and ways
//! to look at what is on disk. None of this is crate code. Every name and text here is
//! invented.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use kernel::api::{Cursor, LogId, Row, Store};
use kernel::engine::Frame;
use kernel::ledger::{
    Correction, Forecast, Origin, Resolution, Resolved, Rule, Score, SettledBy, SetupKey, digest,
};
use kernel::nouns::{
    Belief, BeliefId, BeliefState, Change, Choice, ChoiceTemplateId, Entity, EntityId, Event,
    EventId, EventType, KindId, QuestionTemplateId, SourceId, Span, Time, Value,
};
use kernel::questions::{AnswerShape, Controller, Distribution, Predicate, Question};
use kernel::schema::{Grounding, KindDef};
use store::{Db, rusqlite};

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

/// A new, empty folder under the target's scratch space, unique to this process and call.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("store")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A data folder made for this test.
pub fn fresh(name: &str) -> Db {
    Db::create(&scratch(name)).expect("a new data folder")
}

// ---------------------------------------------------------------------------
// Rows

pub fn event(id: &str, kind: &str, at: Time, entities: &[&str], fields: &[(&str, Value)]) -> Event {
    Event {
        id: EventId::new(id),
        kind: EventType::new(kind),
        at,
        recorded_at: at,
        entities: entities.iter().map(|e| EntityId::new(*e)).collect(),
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
        content_key: Some(format!("key:{id}")),
        supersedes: None,
        deleted: false,
        erased: false,
    }
}

pub fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

pub fn note(id: &str, at: Time, about: &[&str], words: &str) -> Event {
    event(id, "test/note", at, about, &[("text", text(words))])
}

pub fn append_event(db: &Db, log: LogId, e: &Event) {
    db.append(log, e.recorded_at, &[Row::Event(e.clone())], None)
        .expect("the event is appended");
}

pub fn setup(template: &str) -> SetupKey {
    SetupKey {
        template: QuestionTemplateId::new(template),
        observer: None,
        behaviours: Vec::new(),
        model: None,
        prompts: None,
    }
}

pub fn question(subject: &str, opened: Time) -> Question {
    Question {
        template: QuestionTemplateId::new("test/replies-v1"),
        subject: EntityId::new(subject),
        opened,
        due: opened.plus(Span(2 * 86_400)),
        answer: AnswerShape::Outcomes(vec!["yes".into(), "no".into()]),
        settle: Some(Predicate::EventBy {
            event: EventType::new("test/reply"),
        }),
        observer: None,
        void_if: Vec::new(),
        controlled_by: Controller::Others,
        grace: Span(7 * 86_400),
        carriers: vec![SourceId::new("mail")],
        stimulus: None,
        conversation: Vec::new(),
    }
}

pub fn frame(at: Time) -> Frame {
    Frame {
        as_of: at,
        recorded_at: at,
        horizon: at.plus(Span(14 * 86_400)),
        seed: 7,
        setup: setup("test/replies-v1"),
    }
}

pub fn forecast(subject: &str, at: Time) -> Forecast {
    let mut p = BTreeMap::new();
    p.insert("yes".to_owned(), 0.7);
    p.insert("no".to_owned(), 0.3);
    Forecast::new(
        question(subject, at),
        frame(at),
        Distribution::Outcomes(p),
        Origin::Shadow,
        at,
    )
}

pub fn resolution(f: &Forecast, found: &str, at: Time) -> Resolution {
    let mut r = Resolution {
        id: String::new(),
        forecast: f.id.clone(),
        found: Resolved::Value(text(found)),
        by: SettledBy::Rule,
        cites: vec![EventId::new("e-cited")],
        as_of: at,
        recorded_at: at,
    };
    r.id = digest(&r);
    r
}

pub fn correction(f: &Forecast, replaces: &str, found: &str, at: Time) -> Correction {
    let mut c = Correction {
        id: String::new(),
        forecast: f.id.clone(),
        replaces: replaces.to_owned(),
        found: Resolved::Value(text(found)),
        by: SettledBy::You,
        cites: Vec::new(),
        as_of: at,
        recorded_at: at,
    };
    c.id = digest(&c);
    c
}

pub fn score(f: &Forecast, of: &str, value: f64, at: Time) -> Score {
    let mut baselines = BTreeMap::new();
    baselines.insert("base_rate".to_owned(), kernel::ledger::Loss::Number(0.25));
    let mut s = Score {
        id: String::new(),
        forecast: f.id.clone(),
        of: of.to_owned(),
        rule: Rule::Brier,
        value: kernel::ledger::Loss::Number(value),
        baselines,
        setup: f.frame.setup.digest(),
        recorded_at: at,
    };
    s.id = digest(&s);
    s
}

/// A forecast, its resolution and its score, appended to the ledger at `at`.
pub fn scored(db: &Db, subject: &str, at: Time) -> (Forecast, Resolution, Score) {
    let f = forecast(subject, at);
    let r = resolution(&f, "yes", at);
    let s = score(&f, &r.id, 0.18, at);
    db.append(
        LogId::Ledger,
        at,
        &[
            Row::Forecast(f.clone()),
            Row::Resolution(r.clone()),
            Row::Score(s.clone()),
        ],
        None,
    )
    .expect("the ledger rows are appended");
    (f, r, s)
}

pub fn belief(id: &str, about: &str, estimate: Value, at: Time) -> Belief {
    Belief {
        id: BeliefId::new(id),
        version: 1,
        about: EntityId::new(about),
        of: "test/reply-v1:delay".into(),
        estimate,
        spread: Some(0.1),
        confidence: 0.4,
        grounding: Grounding::Fitted,
        state: BeliefState::Candidate,
        evidence: vec![EventId::new("e-evidence")],
        valid_from: at,
        valid_until: None,
        recorded_at: at,
        rolls_back: None,
    }
}

pub fn cursor(source: &str, position: &str, watermark: Time) -> Cursor {
    Cursor {
        source: SourceId::new(source),
        position: position.to_owned(),
        watermark,
    }
}

pub fn choice(subject: &str, wording: &str) -> Choice {
    let mut fields = BTreeMap::new();
    fields.insert("wording".to_owned(), text(wording));
    Choice {
        template: ChoiceTemplateId::new("test/ask"),
        subject: EntityId::new(subject),
        change: Change::Inject(vec![kernel::nouns::Inject {
            event: EventType::new("test/ask"),
            after: Span(3_600),
            fields,
        }]),
    }
}

// ---------------------------------------------------------------------------
// Kinds and entities

/// An invented kind of person, with a key, an observed count, an observed latest text
/// and a stated attribute of each other type.
pub fn person_kind() -> KindDef {
    serde_json::from_value(serde_json::json!({
        "kind": "test/person",
        "version": 1,
        "keys": ["handle"],
        "attributes": {
            "notes": {"type": "number", "unit": "count",
                      "observer": {"count": {"event": "test/note"}}},
            "last_note": {"type": "text",
                          "observer": {"latest": {"event": "test/note", "field": "text"}}},
            "team": {"type": "enum", "values": ["ops", "design"]},
            "remote": {"type": "bool"},
            "started": {"type": "date"},
            "hours": {"type": "number", "unit": "hours"}
        },
        "events": {
            "test/note": {"version": 1, "fields": {"text": {"type": "text"}}}
        }
    }))
    .expect("an invented kind")
}

pub fn person(id: &str, handle: &str) -> Entity {
    let mut keys = BTreeMap::new();
    keys.insert("handle".to_owned(), handle.to_owned());
    let mut stated = BTreeMap::new();
    stated.insert("team".to_owned(), text("ops"));
    stated.insert("remote".to_owned(), Value::Bool(true));
    stated.insert("hours".to_owned(), Value::Number(32.0));
    Entity {
        id: EntityId::new(id),
        kind: KindId::new("test/person"),
        keys,
        stated,
    }
}

pub fn toy_kinds() -> Vec<KindDef> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/_toy");
    let pack = kernel::schema::load_pack(&dir, &[]).expect("the toy pack loads");
    pack.full.kinds.into_values().collect()
}

// ---------------------------------------------------------------------------
// What is on disk

/// Every file under a folder, with its bytes.
pub fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.insert(path.clone(), Vec::new());
                stack.push(path);
            } else {
                out.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }
    out
}

pub fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

/// Every table in a database file, with its row count: virtual tables included, the
/// shadow tables of the full-text index left out (they are its pages, not rows).
pub fn row_counts(path: &Path) -> BTreeMap<String, i64> {
    let conn = rusqlite::Connection::open(path).unwrap();
    let names: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table'
             AND name NOT LIKE 'sqlite_%' AND name NOT LIKE 'search_%'",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    names
        .into_iter()
        .map(|name| {
            let n: i64 = conn
                .query_row(&format!("SELECT count(*) FROM \"{name}\""), [], |r| {
                    r.get(0)
                })
                .unwrap();
            (name, n)
        })
        .collect()
}

/// Every cell of every table in a database file, shadow tables included, as text.
pub fn every_cell(path: &Path) -> Vec<(String, String)> {
    let conn = rusqlite::Connection::open(path).unwrap();
    let names: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut out = Vec::new();
    for name in names {
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{name}\"")).unwrap();
        let columns = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for i in 0..columns {
                let cell = match row.get_ref(i).unwrap() {
                    rusqlite::types::ValueRef::Text(b) | rusqlite::types::ValueRef::Blob(b) => {
                        String::from_utf8_lossy(b).into_owned()
                    }
                    rusqlite::types::ValueRef::Integer(n) => n.to_string(),
                    rusqlite::types::ValueRef::Real(x) => x.to_string(),
                    rusqlite::types::ValueRef::Null => String::new(),
                };
                out.push((name.clone(), cell));
            }
        }
    }
    out
}
