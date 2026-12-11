//! Shared by the kernel's tests: an in-memory store, the toy pack's two forms, and
//! helpers to load the toy pack. None of this is kernel code.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use kernel::api::{Appended, Behaviour, Cursor, Cut, LogId, Row, Rows, Store, StoreError};
use kernel::engine::{Declared, Forms, Rng, View};
use kernel::nouns::{Event, Input, Span, Time, Value};
use kernel::schema::fixtures::{Fixtures, load_fixtures};
use kernel::schema::{BehaviourDef, Grounding, Pack, Target, load_pack};

pub fn toy_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/_toy")
}

pub fn toy() -> (Pack, Fixtures) {
    let pack = load_pack(&toy_dir(), &[]).expect("the toy pack loads");
    let fixtures = load_fixtures(&pack).expect("the toy fixtures load");
    (pack, fixtures)
}

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

/// A copy of the toy pack in a fresh folder, for tests that break it.
pub fn toy_copy(name: &str) -> PathBuf {
    let dest = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("toy-copies")
        .join(name);
    let _ = fs::remove_dir_all(&dest);
    copy_dir(&toy_dir(), &dest);
    dest
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Replace text in one file of a copied pack; the text must be there.
pub fn edit(dir: &Path, file: &str, from: &str, to: &str) {
    let path = dir.join(file);
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "{file} does not contain {from:?}");
    fs::write(&path, text.replacen(from, to, 1)).unwrap();
}

// ---------------------------------------------------------------------------
// The toy pack's forms. Shipped forms live in a library crate; these two exist
// only so the kernel's tests can run the toy world.

pub fn toy_forms() -> Forms {
    let mut forms = Forms::new();
    forms.add("toy_fill", build_fill);
    forms.add("toy_level", build_level);
    forms
}

fn param(params: &BTreeMap<String, Value>, key: &str) -> Result<f64, String> {
    params
        .get(key)
        .and_then(Value::as_number)
        .ok_or_else(|| format!("parameter `{key}` is missing or not a number"))
}

struct Fill {
    declared: Declared,
    p_start: f64,
    rate: f64,
    min_hours: f64,
    max_hours: f64,
}

fn build_fill(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    Ok(Box::new(Fill {
        declared: Declared::from_def(def),
        p_start: param(params, "p_start")?,
        rate: param(params, "rate")?,
        min_hours: param(params, "min_hours")?,
        max_hours: param(params, "max_hours")?,
    }))
}

impl Behaviour for Fill {
    fn governs(&self) -> &Target {
        &self.declared.governs
    }
    fn grounding(&self) -> Grounding {
        self.declared.grounding
    }
    fn settable(&self) -> &[Input] {
        &self.declared.settable
    }
    fn react(&self, view: &View, trigger: &Event, rng: &mut Rng) -> Vec<Event> {
        if !rng.chance(self.p_start) {
            return Vec::new();
        }
        let hours = rng.between(self.min_hours, self.max_hours);
        let litres = (self.rate * hours * 10.0).round() / 10.0;
        let at = trigger.at.plus(Span((hours * 3600.0).round() as i64));
        let mut fields = BTreeMap::new();
        fields.insert("litres".to_owned(), Value::Number(litres));
        vec![Event::draft(
            "_toy/filled",
            at,
            vec![view.entity.clone()],
            fields,
        )]
    }
}

struct Level {
    declared: Declared,
}

fn build_level(
    def: &BehaviourDef,
    _params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    Ok(Box::new(Level {
        declared: Declared::from_def(def),
    }))
}

impl Behaviour for Level {
    fn governs(&self) -> &Target {
        &self.declared.governs
    }
    fn grounding(&self) -> Grounding {
        self.declared.grounding
    }
    fn settable(&self) -> &[Input] {
        &self.declared.settable
    }
    fn react(&self, view: &View, trigger: &Event, _rng: &mut Rng) -> Vec<Event> {
        let level = view.number("level").unwrap_or(0.0);
        let capacity = view.number("capacity").unwrap_or(f64::INFINITY);
        let added = trigger.number("litres").unwrap_or(0.0);
        let mut fields = BTreeMap::new();
        fields.insert(
            "litres".to_owned(),
            Value::Number((level + added).min(capacity)),
        );
        vec![Event::draft(
            "_toy/level",
            trigger.at,
            vec![view.entity.clone()],
            fields,
        )]
    }
}

// ---------------------------------------------------------------------------
// An in-memory store that keeps the trait's promises: rows go to the log they
// belong in, time never runs backwards in a log, an observed record already held
// under its content key is linked rather than added, and a cursor commits with
// its rows.

#[derive(Default)]
pub struct MemStore {
    inner: RefCell<Inner>,
}

#[derive(Default)]
struct Inner {
    logs: BTreeMap<LogId, Vec<Row>>,
    last: BTreeMap<LogId, Time>,
    keys: BTreeSet<String>,
    cursors: Vec<(Time, Cursor)>,
}

impl MemStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Load the toy world's observed events, each at the time it was recorded.
    pub fn with_events(events: &[Event]) -> Self {
        let store = Self::new();
        let mut sorted = events.to_vec();
        sorted.sort_by_key(|e| e.recorded_at);
        for event in sorted {
            store
                .append(
                    LogId::Observed,
                    event.recorded_at,
                    &[Row::Event(event.clone())],
                    None,
                )
                .unwrap();
        }
        store
    }

    pub fn count(&self, log: LogId) -> usize {
        self.inner.borrow().logs.get(&log).map_or(0, Vec::len)
    }
}

impl Store for MemStore {
    fn append(
        &self,
        log: LogId,
        at: Time,
        rows: &[Row],
        cursor: Option<&Cursor>,
    ) -> Result<Appended, StoreError> {
        let mut inner = self.inner.borrow_mut();
        if inner.last.get(&log).is_some_and(|last| at < *last) {
            return Err(StoreError(format!(
                "{log:?}: {at} is before the last append"
            )));
        }
        if cursor.is_some() && log != LogId::Observed {
            return Err(StoreError(
                "a cursor goes with the observed log only".into(),
            ));
        }
        for row in rows {
            if !row.belongs_in(log) {
                return Err(StoreError(format!(
                    "a row of this type does not go in {log:?}"
                )));
            }
            if row.recorded_at() != at {
                return Err(StoreError(
                    "every row in one append is recorded at its time".into(),
                ));
            }
        }
        let mut done = Appended::default();
        for row in rows {
            if let Row::Event(event) = row
                && let Some(key) = &event.content_key
                && !inner.keys.insert(key.clone())
            {
                done.linked += 1;
                continue;
            }
            inner.logs.entry(log).or_default().push(row.clone());
            done.added += 1;
        }
        if let Some(cursor) = cursor {
            inner.cursors.push((at, cursor.clone()));
        }
        inner.last.insert(log, at);
        Ok(done)
    }

    fn read(&self, log: LogId, cut: &Cut) -> Result<Rows, StoreError> {
        let inner = self.inner.borrow();
        let rows = inner
            .logs
            .get(&log)
            .map(|rows| {
                rows.iter()
                    .filter(|r| r.recorded_at() <= cut.recorded_at)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let mut watermarks = BTreeMap::new();
        if log == LogId::Observed {
            for (at, cursor) in &inner.cursors {
                if *at <= cut.recorded_at {
                    watermarks.insert(cursor.source.clone(), cursor.watermark);
                }
            }
        }
        Ok(Rows { rows, watermarks })
    }
}
