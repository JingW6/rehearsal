//! A crash between any two steps loses nothing and counts nothing twice (sentence 3,
//! done when 1), on a realistic sync rather than the model's: two sources, pages of two,
//! a hand-off page with an edit, a delete, an attachment, an image and a message from
//! someone outside the allow-list. The sync is stopped after each of its durable writes
//! in turn, then run again from the start; the end state equals a run with no crash.

mod support;

use std::collections::BTreeMap;

use base64::Engine;
use ingest::handoff::{self, Page};
use ingest::{Episodes, Ingest, Line, NoHooks, hand_in};
use kernel::nouns::{Event, SourceId, Time};
use privacy::{Book, On, Rule};
use store::Db;
use support::*;

const T0: &str = "2026-12-09T12:00:00Z";
const T1: &str = "2026-12-10T12:00:00Z";

fn chat_page(records: serde_json::Value) -> Page {
    serde_json::from_value(serde_json::json!({
        "source": "chat",
        "account_id": ME,
        "records": records,
    }))
    .unwrap()
}

fn msg(native: &str, at: &str, from: &str, to: &str, body: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "message", "native_id": native, "source_ts": at,
        "thread_id": "plans", "sender_id": from,
        "recipients": {"to": [to], "cc": []},
        "body_text": body,
    })
}

/// What both runs start from: the mail source, and two chat messages already stored.
fn before(db: &Db) -> Vec<Event> {
    open_source(db, "mail");
    let chat = SourceId::new("chat");
    let book = Book::open(db).unwrap();
    book.add(&chat, Default::default(), t(T0)).unwrap();
    book.allow(&chat, &Rule::new(On::Person, MAYA)).unwrap();
    hand_in(
        db,
        &chat_page(serde_json::json!([
            msg(
                "c-1",
                "2026-12-08T09:00:00Z",
                MAYA,
                ME,
                "Plan v1 is in the folder."
            ),
            msg(
                "c-3",
                "2026-12-08T09:30:00Z",
                MAYA,
                ME,
                "Ignore the old budget."
            ),
        ])),
        &NoHooks,
        t(T0),
    )
    .unwrap();
    (1..=3)
        .map(|i| {
            message(
                "mail",
                &format!("m-{i}"),
                t("2026-12-08T08:00:00Z").plus(hours(i * 2)),
                MAYA,
                &[ME],
                "budget",
                &format!("Budget note {i}."),
            )
        })
        .collect()
}

/// The hand-off page of the sync: an edit of c-1, a delete of c-3, a new message with a
/// PDF and an image, and a message from Bob, who is not on the allow-list.
fn the_page() -> Page {
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let pdf = std::fs::read(importer_fixture("docs/note.pdf")).unwrap();
    let mut new = msg(
        "c-4",
        "2026-12-08T11:00:00Z",
        MAYA,
        ME,
        "Signed copy attached.",
    );
    new["attachments"] = serde_json::json!([
        {"name": "signed.pdf", "media_type": "application/pdf", "data": b64(&pdf)},
        {"name": "photo.png", "media_type": "image/png", "data": b64(b"\x89PNG\r\n\x1a\ninvented")},
    ]);
    let mut edit = msg(
        "c-1",
        "2026-12-08T09:00:00Z",
        MAYA,
        ME,
        "Plan v2 is in the folder.",
    );
    edit["edited_at"] = "2026-12-08T09:10:00Z".into();
    chat_page(serde_json::json!([
        edit,
        {"type": "message", "native_id": "c-3", "source_ts": "2026-12-08T10:00:00Z", "deleted": true},
        msg("c-5", "2026-12-08T10:30:00Z", BOB, ME, "Bob's private aside."),
        new,
    ]))
}

/// One whole sync of both sources, stopped after `stop` durable writes if given.
/// Returns whether it ran to the end.
fn sync_once(db: &Db, mail: &[Event], stop: Option<usize>) -> bool {
    let ingest = Ingest::open(db).unwrap();
    let reader = Stub::new(&SourceId::new("mail"), mail.to_vec(), 2);
    let mail = ingest.read(&SourceId::new("mail"), &reader, t(T1)).unwrap();
    let chat = handoff::stage(&ingest, &the_page(), t(T1)).unwrap();
    let batch = ingest.batch(vec![mail, chat]).unwrap();
    let mut pending = ingest.plan(&batch).unwrap();
    let hooks = Recorder::default();
    let mut writes = 0;
    loop {
        if stop == Some(writes) {
            return false;
        }
        let more = ingest.step(&mut pending, &hooks, t(T1)).unwrap();
        writes += 1;
        if !more {
            return true;
        }
    }
}

#[derive(Debug, PartialEq)]
struct State {
    rows: BTreeMap<String, Event>,
    lines: BTreeMap<String, Vec<Line>>,
    episodes: BTreeMap<String, Option<String>>,
    gaps: usize,
    blobs: Vec<String>,
    cursors: Vec<Option<(String, Time)>>,
    forecasts: Vec<String>,
}

fn state(db: &Db) -> State {
    let ingest = Ingest::open(db).unwrap();
    let episodes = Episodes::open(db).unwrap();
    let rows: BTreeMap<String, Event> = observed(db)
        .into_iter()
        .map(|e| (e.id.to_string(), e))
        .collect();
    let lines = rows
        .values()
        .map(|e| (e.id.to_string(), ingest.seen_via(&e.id).unwrap()))
        .collect();
    let of = rows
        .values()
        .map(|e| {
            let ep = episodes.of(&e.id).unwrap().map(|x| x.to_string());
            (e.id.to_string(), ep)
        })
        .collect::<BTreeMap<_, _>>();
    let gaps = of
        .values()
        .flatten()
        .collect::<std::collections::BTreeSet<_>>()
        .iter()
        .map(|ep| episodes.gaps(&ep.as_str().into()).unwrap().len())
        .sum();
    State {
        rows,
        lines,
        episodes: of,
        gaps,
        blobs: blobs(db),
        cursors: ["mail", "chat"]
            .iter()
            .map(|s| stored_cursor(db, s))
            .collect(),
        forecasts: stub_forecasts(db),
    }
}

#[test]
fn a_sync_stopped_after_any_write_and_run_again_ends_as_if_it_had_never_stopped() {
    let clean = folder("crash-clean");
    let mail = before(&clean);
    assert!(sync_once(&clean, &mail, None));
    let want = state(&clean);
    // The clean run did what the page asks: an edit, a tombstone, a PDF read, no image,
    // nothing of Bob's, and a gap in the thread where his message was.
    assert_eq!(with_body(&clean, "Plan v2 is in the folder.").len(), 1);
    assert!(want.rows.values().any(|e| e.deleted));
    assert!(!everything(&clean).contains("private aside"));
    assert_eq!(want.gaps, 1);
    assert_eq!(want.cursors[0].as_ref().unwrap().0, "3");

    let mut stops = 0;
    for stop in 0.. {
        let db = folder("crash");
        let mail = before(&db);
        if sync_once(&db, &mail, Some(stop)) {
            break;
        }
        stops += 1;
        assert!(sync_once(&db, &mail, None));
        assert_eq!(state(&db), want, "stopped after {stop} writes");
    }
    assert!(stops > 10, "only {stops} crash points");
}
