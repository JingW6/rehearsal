//! Issue #60. Compare every durable write with the unfiltered scoring loop.
use super::*;
use ingest::{Hooks, Ingest, handoff};
use kernel::api::{Cursor, Cut, LogId, Rows, Store};
use kernel::nouns::SourceId;
use privacy::{Book, On, Rule};
use scoring::ledger::Ledger;
use serde_json::{Value, json};

struct Replay(wire::Loop);

impl Hooks for Replay {
    fn open(&self, db: &Db, event: &Event, now: Time) -> Result<(), String> {
        Fixed::open(&self.0.scoring(), db, event, now).map(|_| ())
    }

    fn settle(&self, db: &Db, now: Time) -> Result<(), String> {
        self.0
            .scoring()
            .settle(db, now)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

fn database() -> Db {
    let db = Db::open(&world_folder("settlement")).unwrap();
    let book = Book::open(&db).unwrap();
    let source = SourceId::new("mail");
    book.add(&source, Default::default(), t("2026-12-01T00:00:00Z"))
        .unwrap();
    book.allow(&source, &Rule::new(On::All, "")).unwrap();
    db
}

fn message(id: &str, time: &str, from: &str) -> Value {
    let sent = from == "sam";
    json!({
        "type": "message", "native_id": id, "source_ts": format!("2026-12-07T{time}:00Z"),
        "sender_id": format!("{from}@example.org"), "is_from_self": sent,
        "recipients": {"to": if sent { vec!["maya@example.org", "dan@example.org"] } else { vec!["sam@example.org"] }},
        "thread_id": "survey", "body_text": id
    })
}

fn page(mark: &str, records: Vec<Value>) -> handoff::Page {
    serde_json::from_value(json!({
        "source": "mail", "account_id": "sam@example.org", "records": records,
        "cursor": {"position": mark, "watermark": mark}
    }))
    .unwrap()
}

fn plan(ingest: &Ingest, page: &handoff::Page, now: Time) -> ingest::Pending {
    let part = handoff::stage(ingest, page, now).unwrap();
    ingest.plan(&ingest.batch(vec![part]).unwrap()).unwrap()
}

fn state(ingest: &Ingest) -> (Rows, Rows, Cursor) {
    let cut = Cut {
        recorded_at: Time::LATEST,
    };
    (
        ingest.db().read(LogId::Observed, &cut).unwrap(),
        ingest.db().read(LogId::Ledger, &cut).unwrap(),
        ingest.cursor(&SourceId::new("mail")).unwrap(),
    )
}

#[test]
fn every_step_matches_full_replay_including_silence_and_late_evidence() {
    let (db, reference) = (database(), database());
    let (live, full) = (
        Ingest::open(&db).unwrap(),
        Ingest::open(&reference).unwrap(),
    );
    let hooks = wire::hooks::<Fixed>(&db);
    let replay = Replay(wire::Loop::read(&reference).unwrap());
    let now = t("2026-12-10T12:00:00Z");
    let mark = "2026-12-10T11:00:00Z";
    let pages = [
        page(
            "2026-12-07T11:00:00Z",
            vec![
                message("carrier", "09:00", "maya"),
                message("request", "10:00", "sam"),
                message("a", "10:10", "other"),
                message("b", "10:11", "other"),
                message("reply", "10:12", "maya"),
            ],
        ),
        // A cursor alone can resolve Dan's silence.
        page(mark, vec![]),
        page(
            mark,
            vec![
                message("c", "10:13", "other"),
                message("late", "10:14", "dan"),
                message("d", "10:15", "other"),
            ],
        ),
        // Removing a reply can also correct a value, without a new sender.
        page(
            mark,
            vec![
                json!({"type":"message","native_id":"reply","source_ts":"2026-12-10T10:00:00Z","deleted":true}),
            ],
        ),
    ];
    for page in &pages {
        let mut actual = plan(&live, page, now);
        let mut expected = plan(&full, page, now);
        while expected.left() > 0 {
            assert_eq!(
                live.step(&mut actual, &*hooks, now).unwrap(),
                full.step(&mut expected, &replay, now).unwrap()
            );
            assert_eq!(
                state(&live),
                state(&full),
                "after step with {} writes left",
                expected.left()
            );
        }
    }
    let ledger = Ledger::read(&db, now).unwrap();
    assert_eq!(ledger.forecasts().len(), 2);
    assert_eq!(ledger.corrections().len(), 2);
    assert!(ledger.rows().iter().all(|r| r.score.is_some()));
}

#[test]
fn a_clock_tick_voids_and_a_restart_finds_a_reply_committed_before_settle() {
    let db = database();
    let root = db.root().to_owned();
    let start = "2026-12-07T10:30:00Z";
    let now = t("2026-12-18T12:00:00Z");
    let hooks = wire::hooks::<Fixed>(&db);
    ingest::hand_in(
        &db,
        &page(start, vec![message("request", "10:00", "sam")]),
        &*hooks,
        t(start),
    )
    .unwrap();
    hooks.settle(&db, now).unwrap();
    assert_eq!(Ledger::read(&db, now).unwrap().voids().len(), 2);

    let ingest = Ingest::open(&db).unwrap();
    let late = page(start, vec![message("reply", "10:20", "maya")]);
    let mut pending = plan(&ingest, &late, now);
    while pending.left() > 1 {
        ingest.step(&mut pending, &*hooks, now).unwrap();
    }
    assert_eq!(state(&ingest).0.rows.len(), 2);
    assert!(Ledger::read(&db, now).unwrap().corrections().is_empty());
    drop(hooks);
    drop(db);
    let db = Db::open(&root).unwrap();
    let hooks = wire::hooks::<Fixed>(&db);
    // The retry has no more records or cursor to commit.
    for _ in 0..2 {
        let result = ingest::hand_in(&db, &late, &*hooks, now).unwrap();
        assert_eq!(result.counts.unchanged, 1);
    }
    let ledger = Ledger::read(&db, now).unwrap();
    assert_eq!(ledger.voids().len(), 1);
    assert_eq!(ledger.corrections().len(), 1);
}

#[test]
fn an_unrelated_record_only_needs_log_positions_after_the_first_settle() {
    let db = database();
    let now = t("2026-12-07T11:00:00Z");
    let hooks = wire::hooks::<Fixed>(&db);
    let batch = page(
        "2026-12-07T11:00:00Z",
        vec![
            message("request", "10:00", "sam"),
            message("one", "10:10", "other"),
            message("two", "10:11", "other"),
        ],
    );
    let ingest = Ingest::open(&db).unwrap();
    let mut pending = plan(&ingest, &batch, now);
    while pending.left() > 1 {
        ingest.step(&mut pending, &*hooks, now).unwrap();
    }
    assert_eq!(Ledger::read(&db, now).unwrap().forecasts().len(), 2);
    // Let the last Settle read the log positions, but make any attempt to
    // fetch history fail deterministically, independent of machine speed.
    db.read_sql(|c| {
        c.execute_batch(
            "CREATE TEMP VIEW observed AS SELECT seq FROM main.observed;
             CREATE TEMP VIEW forecasts AS SELECT seq FROM main.forecasts;",
        )
    })
    .unwrap();
    assert!(!ingest.step(&mut pending, &*hooks, now).unwrap());
}

#[test]
fn another_writer_at_the_same_time_invalidates_the_previous_settlement() {
    let db = database();
    let hooks = wire::hooks::<Fixed>(&db);
    let mark = "2026-12-07T11:00:00Z";
    let now = t(mark);
    ingest::hand_in(
        &db,
        &page(mark, vec![message("request", "10:00", "sam")]),
        &*hooks,
        now,
    )
    .unwrap();
    // A second writer commits an answer at exactly the same time, then stops.
    ingest::hand_in(
        &db,
        &page(mark, vec![message("reply", "10:10", "dan")]),
        &ingest::NoHooks,
        now,
    )
    .unwrap();
    ingest::hand_in(
        &db,
        &page(mark, vec![message("other", "10:20", "other")]),
        &*hooks,
        now,
    )
    .unwrap();
    let ledger = Ledger::read(&db, now).unwrap();
    let scored: Vec<_> = ledger
        .rows()
        .into_iter()
        .filter(|r| r.score.is_some())
        .map(|r| r.subject)
        .collect();
    assert_eq!(scored, [EntityId::new("dan")]);
}

#[test]
fn erasing_evidence_between_appends_invalidates_the_previous_settlement() {
    let db = database();
    let hooks = wire::hooks::<Fixed>(&db);
    let mark = "2026-12-10T11:00:00Z";
    let now = t(mark);
    let ingest = Ingest::open(&db).unwrap();
    let records = vec![
        message("request", "10:00", "sam"),
        message("reply", "10:10", "maya"),
        message("one", "10:15", "other"),
        message("two", "10:20", "other"),
    ];
    let mut part = handoff::stage(&ingest, &page(mark, records), now).unwrap();
    // Erasing a third party named in the response removes the evidence
    // without changing Maya's forecast or advancing a log position.
    let third = EntityId::new("third");
    part.staged[1].record.entities.push(third.clone());
    ingest
        .commit(&ingest.batch(vec![part]).unwrap(), &*hooks, now)
        .unwrap();
    let another = |id| {
        ingest::hand_in(
            &db,
            &page(mark, vec![message(id, "10:30", "other")]),
            &*hooks,
            now,
        )
        .unwrap()
    };
    another("three");
    assert_eq!(db.erase(&store::Target::Entity(third)).unwrap().records, 1);
    another("four");
    let ledger = Ledger::read(&db, now).unwrap();
    assert_eq!(ledger.corrections().len(), 1);
}
