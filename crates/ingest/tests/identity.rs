//! Identity links (sentence 5, done when 4; design §08 "Entity merge"): handles link to
//! entities beside the records, never inside them; every change is a new version; a
//! merge needs two matching signals, and undoing it gives both entities their records
//! back.

mod support;

use ingest::{Identities, NoHooks, hand_in};
use kernel::nouns::{EntityId, EventId};
use support::*;

const MAYA_WORK: &str = "maya.r@work.example";

fn handed(db: &store::Db, native: &str, from: &str, body: &str, now: &str) -> EventId {
    let page = serde_json::from_value(serde_json::json!({
        "source": "chat", "account_id": ME,
        "records": [{
            "type": "message", "native_id": native, "source_ts": "2026-12-08T09:00:00Z",
            "thread_id": native, "sender_id": from,
            "recipients": {"to": [ME], "cc": []}, "body_text": body,
        }],
    }))
    .unwrap();
    hand_in(db, &page, &NoHooks, t(now)).unwrap().stored[0]
        .id
        .clone()
        .unwrap()
}

#[test]
fn a_merge_needs_two_signals_and_undoing_it_gives_both_entities_their_records_back() {
    let db = folder("identity");
    open_source(&db, "chat");
    let home = handed(
        &db,
        "h-1",
        MAYA,
        "See you at the match.",
        "2026-12-10T10:00:00Z",
    );
    let work = handed(
        &db,
        "w-1",
        MAYA_WORK,
        "Board deck is ready.",
        "2026-12-10T10:00:00Z",
    );
    let rows_before = observed(&db);

    let ids = Identities::open(&db).unwrap();
    let maya = EntityId::new("person/maya");
    let maya_r = EntityId::new("person/maya-r");
    ids.link(MAYA, &maya, &["address book"], t("2026-12-10T11:00:00Z"))
        .unwrap();
    ids.link(
        MAYA_WORK,
        &maya_r,
        &["address book"],
        t("2026-12-10T11:00:00Z"),
    )
    .unwrap();
    assert_eq!(ids.entity_of(MAYA).unwrap(), Some(maya.clone()));
    // A handle is matched however it is written.
    assert_eq!(
        ids.entity_of(" Maya@Example.org").unwrap(),
        Some(maya.clone())
    );
    assert_eq!(ids.records_of(&maya).unwrap(), vec![home.clone()]);
    assert_eq!(ids.records_of(&maya_r).unwrap(), vec![work.clone()]);

    // One signal is not enough.
    let refused = ids.merge(
        &maya_r,
        &maya,
        &["same first name"],
        t("2026-12-10T12:00:00Z"),
    );
    assert!(refused.is_err(), "{refused:?}");
    let refused = ids.merge(
        &maya_r,
        &maya,
        &["same first name", "same first name"],
        t("2026-12-10T12:00:00Z"),
    );
    assert!(refused.is_err(), "the same signal twice is one signal");

    let merge = ids
        .merge(
            &maya_r,
            &maya,
            &["same phone number", "signs as Maya R."],
            t("2026-12-10T12:00:00Z"),
        )
        .unwrap();
    assert_eq!(ids.entity_of(MAYA_WORK).unwrap(), Some(maya.clone()));
    let mut both = vec![home.clone(), work.clone()];
    both.sort();
    assert_eq!(ids.records_of(&maya).unwrap(), both);
    assert!(ids.records_of(&maya_r).unwrap().is_empty());

    ids.unmerge(&merge, t("2026-12-10T13:00:00Z")).unwrap();
    assert_eq!(ids.records_of(&maya).unwrap(), vec![home]);
    assert_eq!(ids.records_of(&maya_r).unwrap(), vec![work]);
    assert!(
        ids.unmerge(&merge, t("2026-12-10T14:00:00Z")).is_err(),
        "undone once"
    );

    // Every change is a version; none was rewritten.
    let versions = ids.versions(MAYA_WORK).unwrap();
    let entities: Vec<Option<&str>> = versions
        .iter()
        .map(|v| v.entity.as_ref().map(EntityId::as_str))
        .collect();
    assert_eq!(
        entities,
        [
            Some("person/maya-r"),
            Some("person/maya"),
            Some("person/maya-r")
        ]
    );
    assert_eq!(
        versions[1].signals,
        ["same phone number", "signs as Maya R."]
    );
    assert_eq!(
        versions.iter().map(|v| v.version).collect::<Vec<_>>(),
        [1, 2, 3]
    );

    // The links sit beside the records: no record was changed or added.
    assert_eq!(observed(&db), rows_before);
}
