//! Threading records into episodes (sentence 6): the messages of one thread are one
//! episode, a meeting is its own, and a later version stays in the episode of the one it
//! replaces.

mod support;

use ingest::{AddFile, Episodes, NoHooks, add_file, hand_in};
use kernel::nouns::{EventId, SourceId};
use sources::files::{Format, Options};
use support::*;

fn hand(db: &store::Db, records: serde_json::Value, now: &str) -> Vec<EventId> {
    let page = serde_json::from_value(serde_json::json!({
        "source": "chat", "account_id": ME, "records": records,
    }))
    .unwrap();
    hand_in(db, &page, &NoHooks, t(now))
        .unwrap()
        .stored
        .into_iter()
        .filter_map(|s| s.id)
        .collect()
}

fn m(native: &str, at: &str, thread: &str, body: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "message", "native_id": native, "source_ts": at, "thread_id": thread,
        "sender_id": MAYA, "recipients": {"to": [ME], "cc": []}, "body_text": body,
    })
}

#[test]
fn the_messages_of_one_thread_are_one_episode_and_a_meeting_is_its_own() {
    let db = folder("episodes");
    open_source(&db, "chat");
    let ids = hand(
        &db,
        serde_json::json!([
            m(
                "a",
                "2026-12-08T09:00:00Z",
                "offsite",
                "Where is the offsite?"
            ),
            m("b", "2026-12-08T09:05:00Z", "lunch", "Lunch at one?"),
            m("c", "2026-12-08T09:10:00Z", "offsite", "The lake house."),
        ]),
        "2026-12-10T12:00:00Z",
    );
    let episodes = Episodes::open(&db).unwrap();
    let of = |id: &EventId| episodes.of(id).unwrap().expect("in an episode");
    assert_eq!(of(&ids[0]), of(&ids[2]));
    assert_ne!(of(&ids[0]), of(&ids[1]));
    assert_eq!(
        episodes.records(&of(&ids[0])).unwrap(),
        vec![ids[0].clone(), ids[2].clone()],
        "in source time order"
    );

    // An edit is the next version, in the same episode.
    let edited = hand(
        &db,
        serde_json::json!([m(
            "c",
            "2026-12-08T09:10:00Z",
            "offsite",
            "The lake house, cabin 2."
        )]),
        "2026-12-10T13:00:00Z",
    );
    assert_eq!(of(&edited[0]), of(&ids[0]));

    // Each meeting of a calendar file is an episode of its own.
    open_source(&db, "cal");
    add_file(
        &db,
        &AddFile {
            path: importer_fixture("calendar/calendar.ics"),
            format: Format::Calendar,
            options: Options::default(),
            source: SourceId::new("cal"),
        },
        &NoHooks,
        t("2026-12-10T14:00:00Z"),
    )
    .unwrap();
    let meetings: Vec<EventId> = observed(&db)
        .into_iter()
        .filter(|e| e.kind.as_str() == "event")
        .map(|e| e.id)
        .collect();
    assert!(meetings.len() >= 2);
    let mut theirs: Vec<_> = meetings.iter().map(of).collect();
    theirs.sort();
    theirs.dedup();
    assert_eq!(theirs.len(), meetings.len(), "one episode per meeting");
    assert!(!theirs.contains(&of(&ids[0])));
}
