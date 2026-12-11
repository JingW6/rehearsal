//! Shared by the tests of `sources/files`: where the fixtures are, the options each is
//! read with, and an in-memory store that keeps the kernel's `Store` promises. None of
//! this is crate code.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use kernel::api::{Appended, Cursor, Cut, LogId, Row, Rows, Store, StoreError};
use kernel::nouns::{Event, SourceId, Time, Value};
use kernel::schema::{Pack, load_pack};
use sources::files::{FileSource, Format, Mapping, Options};

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

pub fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel)
}

pub fn toy_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/_toy")
}

pub fn toy() -> Pack {
    load_pack(&toy_dir(), &[]).expect("the toy pack loads")
}

/// When every fixture is handed in.
pub fn fetched() -> Time {
    t("2026-12-10T12:00:00Z")
}

/// Sam Ferro is the owner of every fixture; chat times are written in Berlin.
pub fn sam() -> Options {
    Options {
        me: vec!["sam@example.com".into(), "Sam Ferro".into()],
        zone: Some("Europe/Berlin".into()),
        account: None,
        day_first: None,
    }
}

pub fn bank_layout() -> Mapping {
    Mapping::load(&fixture("money/invented-bank.yaml")).expect("the test layout loads")
}

pub fn toy_layout() -> Mapping {
    Mapping::load(&toy_dir().join("sources/level_readings.yaml")).expect("the toy layout loads")
}

/// One fixture file, the format it is read in, and the options it needs.
pub struct Case {
    pub name: &'static str,
    pub path: PathBuf,
    pub format: Format,
    pub options: Options,
}

impl Case {
    pub fn source(&self) -> FileSource {
        FileSource::new(
            SourceId::new(self.name),
            &self.path,
            self.format.clone(),
            fetched(),
        )
        .with_options(self.options.clone())
    }
}

/// Every fixture file the importers read, one or more per format.
pub fn every_fixture() -> Vec<Case> {
    let bank = Options {
        account: Some("00001234".into()),
        ..sam()
    };
    let case = |name, rel: &str, format, options| Case {
        name,
        path: fixture(rel),
        format,
        options,
    };
    vec![
        case("mbox", "mail/plain.mbox", Format::Mbox, sam()),
        case("takeout", "mail/takeout.mbox", Format::Takeout, sam()),
        case("pst", "mail/archive.pst", Format::Pst, sam()),
        case(
            "whatsapp-ios",
            "chat/whatsapp-ios.txt",
            Format::WhatsApp,
            sam(),
        ),
        case(
            "whatsapp-android",
            "chat/whatsapp-android.txt",
            Format::WhatsApp,
            sam(),
        ),
        case("telegram", "chat/telegram.json", Format::Telegram, sam()),
        case("calendar", "calendar/calendar.ics", Format::Calendar, sam()),
        case("ofx", "money/statement.ofx", Format::Ofx, sam()),
        case("qfx", "money/card.qfx", Format::Qfx, sam()),
        case(
            "bank-csv",
            "money/statement.csv",
            Format::Table(Box::new(bank_layout())),
            bank,
        ),
        case(
            "beancount",
            "money/household.beancount",
            Format::Beancount,
            sam(),
        ),
        case("hledger", "money/household.journal", Format::Hledger, sam()),
        case("pdf", "docs/note.pdf", Format::Pdf, sam()),
        case(
            "sheet",
            "sheets/levels.xlsx",
            Format::Table(Box::new(toy_layout())),
            sam(),
        ),
        Case {
            name: "toy-csv",
            path: toy_dir().join("fixtures/level_readings.csv"),
            format: Format::Table(Box::new(toy_layout())),
            options: sam(),
        },
    ]
}

pub fn find(name: &str) -> Case {
    every_fixture()
        .into_iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no fixture case {name}"))
}

/// Every event of a fixture, read whole.
pub fn events(name: &str) -> Vec<Event> {
    let case = find(name);
    case.source()
        .import()
        .unwrap_or_else(|r| panic!("{name} does not read: {r}"))
        .events
}

pub fn text<'a>(e: &'a Event, field: &str) -> &'a str {
    match e.fields.get(field) {
        Some(Value::Text(t)) => t,
        other => panic!("field {field} of {} is {other:?}, not text", e.id),
    }
}

pub fn json(e: &Event, field: &str) -> serde_json::Value {
    serde_json::from_str(text(e, field)).expect("the field holds JSON")
}

/// The record whose field holds this text.
pub fn with<'a>(events: &'a [Event], field: &str, value: &str) -> &'a Event {
    events
        .iter()
        .find(|e| matches!(e.fields.get(field), Some(Value::Text(t)) if t == value))
        .unwrap_or_else(|| panic!("no record with {field} = {value:?}"))
}

// ---------------------------------------------------------------------------
// An in-memory store with the trait's promises: rows go to the log they belong in, an
// observed record already held under its content key is linked rather than added,
// and a cursor commits with its rows.

#[derive(Default)]
pub struct MemStore {
    inner: RefCell<Inner>,
}

#[derive(Default)]
struct Inner {
    logs: BTreeMap<LogId, Vec<Row>>,
    keys: BTreeSet<String>,
    cursors: BTreeMap<SourceId, Cursor>,
}

impl MemStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn rows(&self) -> usize {
        self.inner.borrow().logs.values().map(Vec::len).sum()
    }

    pub fn cursor(&self, source: &SourceId) -> Option<Cursor> {
        self.inner.borrow().cursors.get(source).cloned()
    }
}

impl Store for MemStore {
    fn append(
        &self,
        log: LogId,
        _at: Time,
        rows: &[Row],
        cursor: Option<&Cursor>,
    ) -> Result<Appended, StoreError> {
        let mut inner = self.inner.borrow_mut();
        let mut done = Appended::default();
        for row in rows {
            if !row.belongs_in(log) {
                return Err(StoreError(format!("a row does not belong in {log:?}")));
            }
            if let Row::Event(e) = row
                && let Some(key) = &e.content_key
                && !inner.keys.insert(key.clone())
            {
                done.linked += 1;
                continue;
            }
            inner.logs.entry(log).or_default().push(row.clone());
            done.added += 1;
        }
        if let Some(c) = cursor {
            inner.cursors.insert(c.source.clone(), c.clone());
        }
        Ok(done)
    }

    fn read(&self, log: LogId, cut: &Cut) -> Result<Rows, StoreError> {
        let inner = self.inner.borrow();
        Ok(Rows {
            rows: inner
                .logs
                .get(&log)
                .map(|rows| {
                    rows.iter()
                        .filter(|r| r.recorded_at() <= cut.recorded_at)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default(),
            watermarks: inner
                .cursors
                .iter()
                .map(|(s, c)| (s.clone(), c.watermark))
                .collect(),
        })
    }
}
