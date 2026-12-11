//! Scope at ingest (sentence 7, done when 3): block rules first, then the allow-list. A
//! record outside scope is never stored: no row, no line, no blob, no text anywhere in
//! the data folder. In a mixed thread only allowed authors are read and the gap is
//! marked.

mod support;

use base64::Engine;
use ingest::{Episodes, NoHooks, Outcome, hand_in, sync};
use kernel::api::Source;
use kernel::nouns::SourceId;
use privacy::{Book, On, Rule};
use support::*;

fn page(records: serde_json::Value) -> ingest::handoff::Page {
    serde_json::from_value(serde_json::json!({
        "source": "team", "account_id": ME, "records": records,
    }))
    .unwrap()
}

fn m(native: &str, at: &str, from: &str, to: &str, body: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "message", "native_id": native, "source_ts": at, "thread_id": "launch",
        "sender_id": from, "recipients": {"to": [to], "cc": []}, "body_text": body,
        "is_from_self": from == ME,
    })
}

#[test]
fn in_a_mixed_thread_only_allowed_authors_are_stored_and_the_gap_is_marked() {
    let db = folder("scope-mixed");
    let team = SourceId::new("team");
    let book = Book::open(&db).unwrap();
    book.add(&team, Default::default(), t("2026-12-01T00:00:00Z"))
        .unwrap();
    book.allow(&team, &Rule::new(On::Person, MAYA)).unwrap();

    let mut bobs = m(
        "3",
        "2026-12-08T09:20:00Z",
        BOB,
        ME,
        "Quietly: the launch slips.",
    );
    bobs["attachments"] = serde_json::json!([{
        "name": "slip.csv", "media_type": "text/csv",
        "data": base64::engine::general_purpose::STANDARD.encode("week,status\n50,slipped\n"),
    }]);
    let blobs_before = blobs(&db);
    let done = hand_in(
        &db,
        &page(serde_json::json!([
            m("1", "2026-12-08T09:00:00Z", MAYA, ME, "Launch is Thursday."),
            m("2", "2026-12-08T09:10:00Z", ME, MAYA, "Thursday works."),
            bobs,
        ])),
        &NoHooks,
        t("2026-12-10T12:00:00Z"),
    )
    .unwrap();
    let outcomes: Vec<Outcome> = done.stored.iter().map(|s| s.outcome).collect();
    assert_eq!(
        outcomes,
        [Outcome::Added, Outcome::Added, Outcome::OutOfScope]
    );
    assert_eq!(done.stored[2].id, None, "no id: nothing was stored");

    let rows = observed(&db);
    assert_eq!(rows.len(), 2);
    let all = everything(&db);
    assert!(!all.contains("launch slips"), "Bob's text is nowhere");
    assert!(!all.contains("50,slipped"), "nor his attachment");
    // The two stored records keep their raw item; Bob's is not kept.
    assert_eq!(blobs(&db).len(), blobs_before.len() + 2);

    let episodes = Episodes::open(&db).unwrap();
    let episode = episodes.of(&rows[0].id).unwrap().unwrap();
    let gaps = episodes.gaps(&episode).unwrap();
    assert_eq!(gaps.len(), 1, "the gap is marked");
    assert_eq!(gaps[0].at, t("2026-12-08T09:20:00Z"));
}

#[test]
fn a_block_rule_wins_over_the_allow_list_and_a_source_with_no_allow_list_stores_nothing() {
    let db = folder("scope-block");
    let mail = SourceId::new("mail");
    let book = Book::open(&db).unwrap();
    book.add(&mail, Default::default(), t("2026-12-01T00:00:00Z"))
        .unwrap();
    let events = vec![
        message(
            "mail",
            "1",
            t("2026-12-08T09:00:00Z"),
            MAYA,
            &[ME],
            "a",
            "Hello from Maya.",
        ),
        message(
            "mail",
            "2",
            t("2026-12-08T10:00:00Z"),
            BOB,
            &[ME],
            "b",
            "Hello from Bob.",
        ),
    ];
    let reader = || -> Vec<(SourceId, Box<dyn Source>)> {
        vec![(mail.clone(), Box::new(Stub::new(&mail, events.clone(), 10)))]
    };

    // Added but with no allow-list: nothing is read, and the cursor still moves.
    sync(&db, reader(), &NoHooks, t("2026-12-10T12:00:00Z")).unwrap();
    assert!(observed(&db).is_empty());
    assert!(!everything(&db).contains("Hello from"));
    assert_eq!(stored_cursor(&db, "mail").unwrap().0, "2");

    // Allow everyone, block Bob: Bob's is never stored, even read again from the start.
    let db = folder("scope-block-2");
    let book = Book::open(&db).unwrap();
    book.add(&mail, Default::default(), t("2026-12-01T00:00:00Z"))
        .unwrap();
    book.allow(&mail, &Rule::new(On::All, "")).unwrap();
    book.block(&mail, &Rule::new(On::Person, BOB)).unwrap();
    let report = sync(&db, reader(), &NoHooks, t("2026-12-10T12:00:00Z")).unwrap();
    let rows = observed(&db);
    assert_eq!(rows.len(), 1);
    assert_eq!(text(&rows[0], "sender_id"), MAYA);
    assert!(!everything(&db).contains("Hello from Bob"));
    assert_eq!(report.sources[0].counts.blocked, 1, "{report:?}");
}
