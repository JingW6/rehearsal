//! Order inside one sync (sentence 4; design §08 defaults "Order inside one sync"):
//! stage everything, sort by source time, then per record: commit the forecasts it opens,
//! make it visible, settle what it answers. The two forecast steps are hooks that 2.2
//! fills; here a stub writes down what it saw.

mod support;

use ingest::{NoHooks, sync};
use kernel::api::Source;
use kernel::nouns::{EventId, SourceId, Time};
use support::*;

fn at(h: u32) -> Time {
    t("2026-12-08T00:00:00Z").plus(hours(i64::from(h)))
}

#[test]
fn records_from_every_source_are_opened_made_visible_and_settled_in_source_time_order() {
    let db = folder("order");
    let a = open_source(&db, "a");
    let b = open_source(&db, "b");
    let c = open_source(&db, "c");
    let a1 = message(
        "a",
        "a1",
        at(9),
        ME,
        &[MAYA],
        "t1",
        "Can you send the plan?",
    );
    let a3 = message("a", "a3", at(11), MAYA, &[ME], "t2", "Here is the plan.");
    let b2 = message("b", "b2", at(10), BOB, &[ME], "t3", "Lunch?");
    let b4 = message("b", "b4", at(12), ME, &[BOB], "t3", "Yes, at one.");
    // The same message as a1, by a third route.
    let c1 = message(
        "c",
        "c1",
        at(9),
        ME,
        &[MAYA],
        "t1",
        "Can you send the plan?",
    );
    let ids = |es: &[&kernel::nouns::Event]| -> Vec<EventId> {
        es.iter().map(|e| e.id.clone()).collect()
    };
    let sorted = ids(&[&a1, &b2, &a3, &b4]);

    let readers: Vec<(SourceId, Box<dyn Source>)> = vec![
        (
            a.clone(),
            Box::new(Stub::new(&a, vec![a1.clone(), a3.clone()], 1)),
        ),
        // B hands its records over newest first.
        (
            b.clone(),
            Box::new(Stub::new(&b, vec![b4.clone(), b2.clone()], 1)),
        ),
        (c.clone(), Box::new(Stub::new(&c, vec![c1.clone()], 1))),
    ];
    let recorder = Recorder::default();
    let now = t("2026-12-10T12:00:00Z");
    let report = sync(&db, readers, &recorder, now).unwrap();
    assert!(
        report.busy.is_empty() && report.failed.is_empty(),
        "{report:?}"
    );

    let saw = recorder.saw.borrow().clone();
    // One open per new record, in source time order; none for the second arrival.
    let opened: Vec<EventId> = saw
        .iter()
        .filter_map(|s| match s {
            Saw::Open { record, .. } => Some(record.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(opened, sorted, "opened in source time order, once each");

    for (i, s) in saw.iter().enumerate() {
        let Saw::Open {
            record,
            at: time,
            visible,
            watermarks,
        } = s
        else {
            continue;
        };
        // Forecasts are committed before the record is visible.
        assert!(
            !visible,
            "{record} was visible when its forecasts were committed"
        );
        // No source claims to have been read past a record that is not yet stored.
        let source = if [&a1.id, &a3.id].contains(&record) {
            &a
        } else {
            &b
        };
        if let Some(mark) = watermarks.get(source) {
            assert!(
                mark < time,
                "{source} read to {mark} before {record} at {time}"
            );
        }
        // The next thing the hooks see is a settle with the record visible.
        match &saw[i + 1] {
            Saw::Settle { visible, .. } => assert!(visible.contains(record)),
            other => panic!("after opening {record} came {other:?}"),
        }
    }

    // After a1 is stored, A is read to just before a3: what it holds up to then is stored.
    let after_a1 = saw
        .iter()
        .find_map(|s| match s {
            Saw::Settle {
                visible,
                watermarks,
            } if visible.contains(&a1.id) => Some(watermarks.clone()),
            _ => None,
        })
        .unwrap();
    let mark = after_a1[&a];
    assert!(at(9) <= mark && mark < at(11), "A read to {mark}");

    // In the end each source is read to its last record, and every forecast is in.
    let last = watermarks(&db, now);
    assert_eq!(last[&a], at(11));
    assert_eq!(last[&b], at(12));
    assert_eq!(stub_forecasts(&db).len(), 4);
    assert_eq!(observed(&db).len(), 4);
}

#[test]
fn a_sync_started_earlier_still_stores_after_another_source_was_written_later() {
    let db = folder("interleaved");
    let a = open_source(&db, "a");
    open_source(&db, "b");
    let early = t("2026-12-10T12:00:00Z");
    let later = t("2026-12-10T12:05:00Z");
    let ingest = ingest::Ingest::open(&db).unwrap();
    let reader = Stub::new(
        &a,
        vec![message(
            "a",
            "a1",
            at(9),
            MAYA,
            &[ME],
            "t",
            "Started early.",
        )],
        1,
    );
    let part = ingest.read(&a, &reader, early).unwrap();
    let mut pending = ingest.plan(&ingest.batch(vec![part]).unwrap()).unwrap();

    // Meanwhile another source is stored, later.
    let page = serde_json::from_value(serde_json::json!({
        "source": "b", "account_id": ME,
        "records": [{"type": "message", "native_id": "b1", "source_ts": "2026-12-08T10:00:00Z",
                     "thread_id": "t", "sender_id": MAYA,
                     "recipients": {"to": [ME], "cc": []}, "body_text": "Stored meanwhile."}],
    }))
    .unwrap();
    ingest::hand_in(&db, &page, &NoHooks, later).unwrap();

    while ingest.step(&mut pending, &NoHooks, early).unwrap() {}
    let stored = with_body(&db, "Started early.");
    assert_eq!(stored.len(), 1);
    assert_eq!(
        stored[0].recorded_at, later,
        "never recorded before the log's last append"
    );
    assert_eq!(stored_cursor(&db, "a").unwrap().0, "1");
}

// The append-time check runs twice per record, once in ingest and once in the
// store. Neither should walk all earlier cursor commits to get the latest time.
#[test]
fn finding_the_last_append_does_not_scan_cursor_history() {
    use kernel::api::{Cursor, LogId, Store};
    use store::rusqlite::StatementStatus;
    let db = folder("cursor-history");
    let source = open_source(&db, "mail");
    for n in 1..=24 {
        let cursor = Cursor {
            source: source.clone(),
            position: n.to_string(),
            watermark: at(n),
        };
        db.append(LogId::Observed, at(n), &[], Some(&cursor))
            .unwrap();
    }
    ingest::Ingest::open(&db).unwrap();
    db.read_sql(|c| {
        let mut q = c.prepare("SELECT max(recorded_at) FROM cursors")?;
        assert_eq!(q.query_row([], |row| row.get::<_, i64>(0))?, at(24).0);
        assert_eq!(q.get_status(StatementStatus::FullscanStep), 0);
        Ok(())
    })
    .unwrap();
}
