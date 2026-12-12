//! Issue #53: two requests to the same person in the same second are two questions. A
//! question is told apart by the record that opened it, or any version of that record,
//! both among the questions one record opens and in the ledger it is committed to. The same
//! request presented again (after a crash and a restart, through another route, or as an
//! edit at its source) opens nothing new. A forecast committed before questions named
//! their stimulus keeps the rule it was committed under: template, subject and opening.

mod support;

use std::collections::BTreeMap;

use kernel::api::{LogId, Row, Store};
use kernel::ledger::Forecast;
use kernel::nouns::{Event, EventId, Span, Value};
use support::*;

/// Each forecast's subject and the record it names as its stimulus, sorted.
fn opened_by(db: &dyn Store) -> Vec<(String, Option<String>)> {
    let mut out: Vec<_> = db
        .read(
            LogId::Ledger,
            &kernel::api::Cut {
                recorded_at: kernel::nouns::Time::LATEST,
            },
        )
        .unwrap()
        .rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Forecast(f) => Some((
                f.question.subject.to_string(),
                f.question.stimulus.map(|s| s.to_string()),
            )),
            _ => None,
        })
        .collect();
    out.sort();
    out
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, Option<String>)> {
    list.iter()
        .map(|(who, by)| (who.to_string(), Some(by.to_string())))
        .collect()
}

#[test]
fn two_requests_to_the_same_people_in_the_same_second_open_a_forecast_each() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("same-second");
    let stub = Stub::saying(0.6);
    let at = mon("10:00");

    let (first, _) = deliver(&db, &s, &stub, &sent_to("s1", at, "mail", &[MAYA, DAN]), at);
    let (second, _) = deliver(&db, &s, &stub, &sent_to("s3", at, "mail", &[MAYA, DAN]), at);
    assert_eq!(first.len(), 2);
    assert_eq!(
        second.len(),
        2,
        "the second request is a question of its own"
    );
    assert!(second.iter().all(|o| o.live));
    assert_eq!(
        opened_by(&db.db),
        pairs(&[(DAN, "s1"), (DAN, "s3"), (MAYA, "s1"), (MAYA, "s3")])
    );
}

#[test]
fn a_request_opened_again_after_a_crash_and_a_restart_through_another_route_opens_nothing_new() {
    let world = world();
    let db = Folder::new("retry");
    let stub = Stub::saying(0.6);
    let at = mon("10:00");
    let s1 = sent_to("s1", at, "mail", &[MAYA, DAN]);

    // The hook commits the request's forecasts, and the process stops before the
    // request is stored.
    let opened = scoring(&world).open(&db.db, &s1, at, &stub).unwrap();
    assert_eq!(opened.len(), 2);

    // A restart: the folder opened again, a new loop over the same world. The same
    // request comes back through another export of the same account: the same record,
    // with another line in `seen_via` and another thread id.
    let again = db.reopen();
    let s = scoring(&world);
    let mut other = s1.clone();
    other.fields.insert(
        "seen_via".into(),
        Value::Text(
            serde_json::json!([{"source": "mail", "account_id": "takeout", "native_id": "<s1>"}])
                .to_string(),
        ),
    );
    other
        .fields
        .insert("thread_id".into(), Value::Text("gmail-thread-7".into()));
    let (retried, _) = deliver(&again, &s, &stub, &other, mon("10:05"));
    assert!(retried.is_empty(), "{retried:#?}");

    // Its twin in the same second, stored for the first time, is two questions more.
    let (twin, _) = deliver(
        &again,
        &s,
        &stub,
        &sent_to("s3", at, "mail", &[MAYA, DAN]),
        mon("10:05"),
    );
    assert_eq!(twin.len(), 2);
    assert_eq!(
        opened_by(&again),
        pairs(&[(DAN, "s1"), (DAN, "s3"), (MAYA, "s1"), (MAYA, "s3")])
    );
}

/// The next version of `of` at its source: new text, the same sent time.
fn edit(of: &Event, id: &str, version: f64) -> Event {
    let mut e = of.clone();
    e.id = EventId::new(id);
    e.content_key = Some(format!("key:{id}"));
    e.supersedes = Some(of.id.clone());
    e.fields.insert(
        "body_text".into(),
        Value::Text(format!("an edited note, {id}")),
    );
    e.fields.insert("version".into(), Value::Number(version));
    e
}

#[test]
fn an_edit_of_a_request_at_its_source_opens_nothing_new() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("edit");
    let stub = Stub::saying(0.6);
    let s1 = sent("s1", mon("10:00"), "chat", MAYA);
    assert_eq!(deliver(&db, &s, &stub, &s1, mon("10:00")).0.len(), 1);

    let v2 = edit(&s1, "s1-v2", 2.0);
    let v3 = edit(&v2, "s1-v3", 3.0);
    assert!(deliver(&db, &s, &stub, &v2, mon("10:02")).0.is_empty());
    assert!(deliver(&db, &s, &stub, &v3, mon("10:04")).0.is_empty());
    assert_eq!(opened_by(&db.db), pairs(&[(MAYA, "s1")]));
}

#[test]
fn a_forecast_committed_before_questions_named_their_stimulus_holds_its_opening_as_before() {
    let world = world();
    let s = scoring(&world);
    let stub = Stub::saying(0.6);
    let at = mon("10:00");
    let s1 = sent("s1", at, "mail", MAYA);

    // The row as the forecaster wrote it before questions named their stimulus (#52).
    let made = Folder::new("legacy-made");
    let o = s.open(&made.db, &s1, at, &stub).unwrap().remove(0);
    let mut question = o.forecast.question.clone();
    question.stimulus = None;
    let legacy = Forecast::new(
        question,
        o.forecast.frame.clone(),
        o.forecast.distribution.clone(),
        o.forecast.origin,
        o.forecast.committed_at,
    );
    let db = Folder::new("legacy");
    db.append(LogId::Ledger, at, &[Row::Forecast(legacy)], None)
        .unwrap();
    let mut stored = s1.clone();
    stored.recorded_at = at;
    db.append(
        LogId::Observed,
        at,
        &[Row::Event(stored)],
        Some(&cursor("mail", at)),
    )
    .unwrap();

    // A record it cannot be told apart from, in the same second, opens nothing for
    // Maya: the old row may be its forecast.
    let (same, _) = deliver(&db, &s, &stub, &sent("s3", at, "mail", MAYA), mon("10:01"));
    assert!(same.is_empty(), "{same:#?}");
    // A second later it is a question of its own.
    let next = at.plus(Span(1));
    let (later, _) = deliver(
        &db,
        &s,
        &stub,
        &sent("s4", next, "mail", MAYA),
        mon("10:01"),
    );
    assert_eq!(later.len(), 1);
    let by: BTreeMap<_, _> = opened_by(&db.db)
        .into_iter()
        .map(|(_, s)| (s, ()))
        .collect();
    assert_eq!(
        by.keys().cloned().collect::<Vec<_>>(),
        vec![None, Some("s4".to_owned())]
    );
}
