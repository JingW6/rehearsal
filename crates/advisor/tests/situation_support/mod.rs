//! Shared by the tests of situations (package 4.2): the people pack's invented world, a
//! source read past the trigger's window, and one data folder in which Tomas's
//! unanswered ask has raised a situation whose choices have been played. Each test gets
//! its own copy of that folder. No test calls a model: the people pack's behaviours run
//! as they are, and the classifier is a script. Every name and text here is invented.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use advisor::runs::Runs;
use advisor::situations::{Advisor, Classified, Classify, Drafted, Role, Situation};
use advisor::triggers::{self, Template};
use kernel::api::{Cursor, LogId, Row, Store};
use kernel::engine::World;
use kernel::nouns::{EntityId, Event, EventId, EventType, SourceId, Span, Time, Value};
use kernel::schema::load_pack;
use store::Db;

use crate::support::{people, scratch, t};

pub const DAY: Span = Span(86_400);

/// When the situation is raised: at the first sync after the fixtures' fortnight, in
/// which Tomas's ask of 3 March went unanswered.
pub fn raised() -> Time {
    t("2026-03-13T09:00:00Z")
}

/// Few runs per choice: these tests read what the gate and the records do, not shares.
pub fn runs() -> Runs {
    Runs { first: 8, max: 8 }
}

pub fn tomas() -> EntityId {
    EntityId::new("tomas")
}

pub fn pack_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people")
}

/// The people pack's trigger templates. All of them load.
pub fn templates() -> Vec<Template> {
    let pack = load_pack(&pack_dir(), &[]).expect("the people pack loads");
    let (found, problems) = triggers::load(&[pack]);
    assert!(problems.is_empty(), "{problems:?}");
    found
}

pub fn world() -> World {
    people().0
}

pub fn cursor(source: &str, watermark: Time) -> Cursor {
    Cursor {
        source: SourceId::new(source),
        position: watermark.to_string(),
        watermark,
    }
}

/// The last time anything was stored in the observed log.
fn last_recorded(db: &Db) -> Time {
    Time(
        db.read_sql(|c| {
            c.query_row(
                "SELECT max(coalesce((SELECT max(recorded_at) FROM observed), 0),
                            coalesce((SELECT max(recorded_at) FROM cursors), 0))",
                [],
                |r| r.get(0),
            )
        })
        .unwrap(),
    )
}

/// The source "mail" read to `watermark` at `now`.
pub fn read_to(db: &Db, watermark: Time, now: Time) {
    let at = now.max(last_recorded(db));
    db.append(LogId::Observed, at, &[], Some(&cursor("mail", watermark)))
        .unwrap();
}

/// An event in the observed log, stored at `at` or after the last thing stored.
pub fn record(
    db: &Db,
    id: &str,
    kind: &str,
    at: Time,
    entities: &[&str],
    fields: &[(&str, Value)],
) -> Event {
    let e = Event {
        id: EventId::new(id),
        kind: EventType::new(kind),
        at,
        recorded_at: at.max(last_recorded(db)),
        entities: entities.iter().map(|e| EntityId::new(*e)).collect(),
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
        content_key: None,
        supersedes: None,
        deleted: false,
        erased: false,
    };
    db.append(
        LogId::Observed,
        e.recorded_at,
        &[Row::Event(e.clone())],
        None,
    )
    .unwrap();
    e
}

/// A message you sent to Tomas at `at`. `says` is what a scripted classifier reads.
pub fn sent_to_tomas(db: &Db, id: &str, at: Time, says: &str) -> Event {
    record(
        db,
        id,
        scoring::observe::MESSAGE,
        at,
        &[],
        &[
            ("is_from_self", Value::Bool(true)),
            (
                "recipients",
                Value::Text(serde_json::json!({"to": ["tomas"]}).to_string()),
            ),
            ("says", Value::Text(says.to_owned())),
        ],
    )
}

/// Tomas's ask answered: the loop closed without the situation.
pub fn answered(db: &Db, id: &str, at: Time) -> Event {
    record(db, id, "people/answered", at, &["tomas"], &[])
}

/// A new data folder with the people pack's observed log and a source read past the
/// unanswered ask's window. No situation yet.
pub fn fresh(name: &str) -> Db {
    let db = Db::create(&scratch(name)).expect("a new data folder");
    let (_, events) = people();
    crate::support::observe(&db, &events);
    read_to(&db, raised(), raised());
    db
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// The folder every test starts from, made once: Tomas's situation raised at
/// [`raised`], its choices played, and shown.
pub fn template() -> &'static Path {
    static TEMPLATE: OnceLock<PathBuf> = OnceLock::new();
    TEMPLATE.get_or_init(|| {
        let db = fresh("situation-template");
        let world = world();
        let advisor = Advisor::new(&db, &world, templates())
            .unwrap()
            .with_runs(runs());
        let passed = advisor.pass(raised()).unwrap();
        assert_eq!(passed.raised.len(), 1, "{passed:?}");
        advisor.simulate(raised()).unwrap();
        let passed = advisor.pass(raised()).unwrap();
        assert_eq!(passed.shown.len(), 1, "{passed:?}");
        db.root().to_path_buf()
    })
}

/// A copy of the template folder, for one test.
pub fn shown(name: &str) -> Db {
    let dir = scratch(name);
    copy_dir(template(), &dir);
    Db::open(&dir).expect("the copied data folder opens")
}

/// The one situation in a folder.
pub fn the_situation(advisor: &Advisor<'_>) -> Situation {
    let all = advisor.situations().unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    all.into_iter().next().unwrap()
}

pub fn choice_with(s: &Situation, role: Role) -> &Drafted {
    s.choices.iter().find(|c| c.role == role).unwrap()
}

/// A classifier that reads the `says` field of a message: `"<choice id> <p>"` assigns
/// that probability to that choice, `"other <p>"` to something not listed, and anything
/// else is a failure, as a model that is down would be.
pub struct Scripted;

impl Classify for Scripted {
    fn classify(&self, message: &Event, choices: &[Drafted]) -> Result<Classified, String> {
        let says = message
            .fields
            .get("says")
            .and_then(Value::as_text)
            .ok_or("nothing to read")?;
        let (label, p) = says.split_once(' ').ok_or("no label")?;
        let p: f64 = p.parse().map_err(|_| "no probability")?;
        let mut out = Classified {
            choices: vec![0.0; choices.len()],
            other: 0.0,
        };
        if label == "other" {
            out.other = p;
        } else {
            let i = choices
                .iter()
                .position(|c| c.choice.as_str() == label)
                .ok_or("no such choice")?;
            out.choices[i] = p;
        }
        Ok(out)
    }
}

/// The ledger rows that settle or correct a forecast.
pub fn settlement_rows(db: &Db, forecast: &kernel::nouns::ForecastId) -> usize {
    db.read(
        LogId::Ledger,
        &kernel::api::Cut {
            recorded_at: Time(i64::MAX / 4),
        },
    )
    .unwrap()
    .rows
    .iter()
    .filter(|r| match r {
        Row::Resolution(x) => x.forecast == *forecast,
        Row::Correction(x) => x.forecast == *forecast,
        _ => false,
    })
    .count()
}

/// The events about a situation in the observed log, oldest first.
pub fn situation_events(db: &Db, situation: &str) -> Vec<Event> {
    let rows = db
        .read(
            LogId::Observed,
            &kernel::api::Cut {
                recorded_at: Time(i64::MAX / 4),
            },
        )
        .unwrap()
        .rows;
    rows.into_iter()
        .filter_map(|r| match r {
            Row::Event(e) if e.touches(&EntityId::new(situation)) => Some(e),
            _ => None,
        })
        .collect()
}

/// The scoring crate's settle over everything in the ledger, as the shared settle job
/// runs it.
pub fn settle(db: &Db, world: &World, now: Time) {
    let scoring = scoring::Scoring::new(world, Vec::new(), Default::default());
    scoring.settle(db, now).expect("everything here settles");
}

pub fn fields(e: &Event) -> BTreeMap<String, String> {
    e.fields
        .iter()
        .map(|(k, v)| (k.clone(), v.as_text().unwrap_or_default().to_owned()))
        .collect()
}
