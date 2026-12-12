//! Issue #53 tells forecasts apart by the record their question names (#52). A forecast
//! whose question names none, as every forecast stored before #52, is stored in the shape
//! it always had and reads back unchanged; one that names its stimulus keeps it.

mod support;

use std::collections::BTreeSet;

use kernel::api::{Cut, LogId, Row, Store};
use kernel::ledger::Forecast;
use kernel::nouns::{EventId, Time};
use support::*;

/// The question column of a stored forecast.
fn stored_question(db: &store::Db, id: &str) -> serde_json::Value {
    let text: String = db
        .read_sql(|c| {
            c.query_row("SELECT question FROM forecasts WHERE id = ?1", [id], |r| {
                r.get(0)
            })
        })
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn a_forecast_whose_question_names_no_stimulus_is_stored_and_read_as_before() {
    let db = fresh("stimulus");
    let at = t("2026-03-02T08:00:00Z");
    let unnamed = forecast("people/ines-okafor", at);
    let mut question = unnamed.question.clone();
    question.stimulus = Some(EventId::new("e-request"));
    let named = Forecast::new(
        question,
        unnamed.frame.clone(),
        unnamed.distribution.clone(),
        unnamed.origin,
        at,
    );
    db.append(
        LogId::Ledger,
        at,
        &[Row::Forecast(unnamed.clone()), Row::Forecast(named.clone())],
        None,
    )
    .unwrap();

    // The columns of a question before the change, and no other: the subject is kept
    // in its own column.
    let old = stored_question(&db, unnamed.id.as_str());
    let keys: BTreeSet<&str> = old
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let before: BTreeSet<&str> = [
        "template",
        "opened",
        "due",
        "answer",
        "settle",
        "observer",
        "void_if",
        "controlled_by",
        "grace",
        "carriers",
    ]
    .into();
    assert_eq!(keys, before, "{old}");
    assert_eq!(
        stored_question(&db, named.id.as_str())["stimulus"],
        "e-request"
    );
    assert_ne!(named.id, unnamed.id);

    let rows = db
        .read(
            LogId::Ledger,
            &Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap()
        .rows;
    assert_eq!(rows, vec![Row::Forecast(unnamed), Row::Forecast(named)]);
}
