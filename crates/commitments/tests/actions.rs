//! Your corrections (Build 8): you can correct an item's owner or its date, and the
//! correction is stored as your action, an observed event from "you, in the app". An
//! action in the log that has not reached its item yet is applied when actions are next
//! read.

mod support;

use commitments::actions::{CONFIRMED, CORRECTED};
use commitments::extract::{Extraction, NoPeople};
use commitments::{APP_SOURCE, CommitmentsError, Correction, Party, State};
use kernel::api::{LogId, Row, Store};
use kernel::nouns::{Event, EventId, EventType, Time, Value};
use support::*;

fn observed(db: &store::Db, kind: &str) -> Vec<Event> {
    let rows = db
        .read(
            LogId::Observed,
            &kernel::api::Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap();
    rows.rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Event(e) if e.kind.as_str() == kind => Some(e),
            _ => None,
        })
        .collect()
}

#[test]
fn a_correction_of_owner_and_date_is_stored_as_your_action() {
    let folder = Folder::graduated("actions-correct");
    let c = folder.commitments();
    let e = message(
        "m1",
        start(),
        MAIL,
        MAYA,
        &[YOU],
        "t",
        "Dan will send the slides by Friday.",
    );
    put(&folder, &e, start());
    let found = promise(
        "Dan will send the slides by Friday.",
        "send the slides",
        "author",
        "recipient",
        Some("2026-01-09"),
        0.9,
    );
    let id = c
        .apply(
            &record_of(&folder, &e.id),
            &Extraction {
                found: vec![found],
                label: String::new(),
            },
            &NoPeople,
            start(),
        )
        .unwrap()
        .items
        .remove(0);

    let at = start().plus(hours(2));
    let fix = Correction {
        owner: Some(DAN.into()),
        due: Some("2026-01-13".into()),
    };
    let item = c.correct(&id, &fix, &NoPeople, at).unwrap();
    assert_eq!(
        item.owner,
        Party::Person {
            handle: DAN.into(),
            entity: None
        }
    );
    assert_eq!(item.due, Some(t("2026-01-13T23:59:59Z")));
    assert_eq!(
        item.sentence, "Dan will send the slides by Friday.",
        "the sentence stays as said"
    );

    let stored = observed(&folder, CORRECTED);
    assert_eq!(stored.len(), 1);
    let field = |k: &str| stored[0].fields.get(k).cloned();
    assert_eq!(field("source"), Some(Value::Text(APP_SOURCE.into())));
    assert_eq!(field("item"), Some(Value::Text(id.clone())));
    assert_eq!(field("owner"), Some(Value::Text(DAN.into())));
    assert_eq!(field("due"), Some(Value::Text("2026-01-13".into())));
    assert_eq!(stored[0].at, at);

    // Nothing else is stored, and a correction that names nothing is refused.
    let none = c.correct(&id, &Correction::default(), &NoPeople, at);
    assert!(
        matches!(none, Err(CommitmentsError::Refused(_))),
        "{none:?}"
    );
    let bad = c.correct(
        &id,
        &Correction {
            owner: None,
            due: Some("next week".into()),
        },
        &NoPeople,
        at,
    );
    assert!(matches!(bad, Err(CommitmentsError::Refused(_))), "{bad:?}");
    assert_eq!(observed(&folder, CORRECTED).len(), 1);
}

#[test]
fn an_action_in_the_log_reaches_its_item_when_actions_are_next_read() {
    let folder = Folder::graduated("actions-catch-up");
    let c = folder.commitments();
    let e = message(
        "m1",
        start(),
        "chat",
        MAYA,
        &[YOU],
        "t",
        "I'll check the numbers.",
    );
    put(&folder, &e, start());
    let found = promise(
        "I'll check the numbers.",
        "check the numbers",
        "author",
        "recipient",
        Some("2026-01-09"),
        0.9,
    );
    let id = c
        .apply(
            &record_of(&folder, &e.id),
            &Extraction {
                found: vec![found],
                label: String::new(),
            },
            &NoPeople,
            start(),
        )
        .unwrap()
        .items
        .remove(0);
    assert_eq!(
        c.item(&id).unwrap().unwrap().state,
        State::Maybe,
        "a new source"
    );

    // Your confirmation reached the log, as from another copy of the app, but not the item.
    let at = start().plus(hours(1));
    let action = Event {
        id: EventId::new("app-elsewhere"),
        kind: EventType::new(CONFIRMED),
        at,
        recorded_at: at,
        entities: Vec::new(),
        fields: [
            ("source".to_owned(), Value::Text(APP_SOURCE.into())),
            ("item".to_owned(), Value::Text(id.clone())),
        ]
        .into(),
        content_key: None,
        supersedes: None,
        deleted: false,
        erased: false,
    };
    folder
        .append(LogId::Observed, at, &[Row::Event(action)], None)
        .unwrap();
    assert_eq!(c.catch_up(&NoPeople, at).unwrap(), 1);
    let item = c.item(&id).unwrap().unwrap();
    assert_eq!(
        (item.state, item.answered.as_deref()),
        (State::Open, Some("confirmed"))
    );
    assert_eq!(c.catch_up(&NoPeople, at).unwrap(), 0, "once");
}
