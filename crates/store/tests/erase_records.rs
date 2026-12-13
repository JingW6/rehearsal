//! Package 6.3, builds 2 and 3: erasing a set of records, which `purge <source>` and a
//! source's retention period both ask for. The records' content goes, with every version
//! of each and the copies only they held; forecasts whose question or settlement cites
//! them lose their text; beliefs drawn from them are marked; runs whose history held them
//! are not replayable. The people they name, and every other record, stay.

mod support;

use std::collections::BTreeSet;

use kernel::api::{LogId, Row, Store};
use kernel::ledger::Resolved;
use kernel::nouns::{EventId, Value};
use store::Target;
use support::*;

const NOOR: &str = "people/noor-halvorsen";

#[test]
fn erasing_records_takes_their_content_and_what_cites_them() {
    let db = fresh("erase-records");
    let t0 = t("2026-05-01T08:00:00Z");
    let t1 = t("2026-05-02T08:00:00Z");
    let t2 = t("2026-05-03T08:00:00Z");
    db.put_kind(&person_kind(), t0).unwrap();
    db.put_entity(&person(NOOR, "noor@example.invalid"), t0)
        .unwrap();
    let run = db
        .record_run(&frame(t2), &choice(NOOR, "ask noor"), 0, t2)
        .unwrap();

    let gone = note(
        "e-gone",
        t1,
        &[NOOR],
        "the saffron ledger from the old chat",
    );
    let kept = note("e-kept", t1, &[NOOR], "a note from the mail archive");
    db.append(
        LogId::Observed,
        t1,
        &[Row::Event(gone.clone()), Row::Event(kept.clone())],
        Some(&cursor("chat", "1", t1)),
    )
    .unwrap();
    let mut edited = note("e-gone-2", t2, &[NOOR], "the saffron ledger, edited");
    edited.supersedes = Some(gone.id.clone());
    append_event(&db, LogId::Observed, &edited);
    db.attach(&gone.id, b"the saffron ledger scan").unwrap();
    db.put_vector(&gone.id, "test-embed", &[0.5, 0.25]).unwrap();

    // A forecast settled by the record to be erased, and one settled by another.
    let f_gone = forecast(NOOR, t1);
    let mut r_gone = resolution(&f_gone, "saffron", t1);
    r_gone.cites = vec![gone.id.clone()];
    r_gone.id = kernel::ledger::digest(&{
        let mut r = r_gone.clone();
        r.id = String::new();
        r
    });
    let s_gone = score(&f_gone, &r_gone.id, 0.2, t1);
    db.append(
        LogId::Ledger,
        t1,
        &[
            Row::Forecast(f_gone.clone()),
            Row::Resolution(r_gone.clone()),
            Row::Score(s_gone),
        ],
        None,
    )
    .unwrap();
    let (f_kept, _, _) = scored(&db, "people/someone-else", t1);
    let mut drawn = belief("b-drawn", NOOR, text("keeps a saffron ledger"), t1);
    drawn.evidence = vec![gone.id.clone()];
    let other = belief("b-other", NOOR, Value::Number(3.0), t1);
    db.append(
        LogId::Beliefs,
        t1,
        &[Row::Belief(drawn), Row::Belief(other)],
        None,
    )
    .unwrap();
    db.snapshot(t("2026-05-03T09:00:00Z")).unwrap();

    let ids: BTreeSet<EventId> = [gone.id.clone()].into();
    let erased = db.erase(&Target::Records(ids)).unwrap();
    assert_eq!(erased.records, 2, "the record and its later version");
    assert_eq!((erased.blobs, erased.snapshots, erased.runs), (1, 1, 1));
    assert_eq!(erased.beliefs, 1, "only the belief drawn from it");

    let cell =
        |sql: &str| -> String { db.read_sql(|c| c.query_row(sql, [], |r| r.get(0))).unwrap() };
    let count = |sql: &str| -> i64 { db.read_sql(|c| c.query_row(sql, [], |r| r.get(0))).unwrap() };
    assert_eq!(count("SELECT count(*) FROM observed"), 3, "rows stay");
    assert_eq!(
        count("SELECT count(*) FROM observed WHERE erased AND fields = '{}'"),
        2
    );
    assert!(cell("SELECT fields FROM observed WHERE id = 'e-kept'").contains("mail archive"));
    for path in std::iter::once(db.db_path()).chain(db.snapshots().unwrap()) {
        let copy = db.open_copy(&path).unwrap();
        let text: String = copy
            .query_row("SELECT group_concat(fields, ' ') FROM observed", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(!text.contains("saffron"), "{}: {text}", path.display());
    }
    assert!(!contains(&std::fs::read(db.db_path()).unwrap(), b"saffron"));

    // The ledger keeps its numbers; the text of what the record settled goes.
    let found: String = db
        .read_sql(|c| {
            c.query_row(
                "SELECT found FROM resolutions WHERE forecast = ?1",
                [f_gone.id.as_str()],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert!(!found.contains("saffron"), "{found}");
    assert_eq!(
        count("SELECT count(*) FROM scores WHERE erased"),
        1,
        "its score is marked, not removed"
    );
    assert_eq!(count("SELECT count(*) FROM scores"), 2);
    let kept_subject: Option<String> = db
        .read_sql(|c| {
            c.query_row(
                "SELECT subject FROM forecasts WHERE id = ?1",
                [f_kept.id.as_str()],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(kept_subject.as_deref(), Some("people/someone-else"));

    // Noor stays: only the records went.
    assert_eq!(
        count(&format!(
            "SELECT count(*) FROM entities WHERE id = '{NOOR}' AND NOT erased"
        )),
        1
    );
    assert_eq!(
        count("SELECT count(*) FROM beliefs WHERE id = 'b-other' AND NOT erased"),
        1
    );
    let replayable: bool = db
        .read_sql(|c| {
            c.query_row("SELECT replayable FROM runs WHERE seq = ?1", [run], |r| {
                r.get(0)
            })
        })
        .unwrap();
    assert!(!replayable, "a run whose history held the record");
    let _ = Resolved::Value(text(""));
}
