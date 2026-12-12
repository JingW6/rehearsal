//! Sentences 4, 5 and 11 of the issue, and "done when" 3 and 5: silence settles only
//! once every source that carried the person in the last 90 days is read past the due
//! time; after 7 days of grace it is void, "not observable"; late evidence adds a
//! correction row that replaces the earlier one in every score, and the first row
//! stays; every void carries a listed reason; simulated and proposed events change
//! nothing.

mod support;

use std::collections::BTreeMap;

use kernel::api::{LogId, Row, Store};
use kernel::ledger::Resolved;
use kernel::nouns::{
    EntityId, Event, EventId, EventType, QuestionTemplateId, SourceId, Time, Value,
};
use kernel::questions::{VoidIf, VoidReason};
use scoring::ledger::{Ledger, Status, void_named};
use support::*;

fn ledger(db: &Folder) -> Ledger {
    Ledger::read(&db.db, Time::LATEST).unwrap()
}

fn no() -> Status {
    Status::Value(Value::Text("no".into()))
}

fn yes() -> Status {
    Status::Value(Value::Text("yes".into()))
}

/// Maya wrote by chat on 20 February and by mail on 25 February.
fn maya_wrote_by_chat_and_mail(db: &Folder, s: &scoring::Scoring) {
    let then = t("2026-03-01T12:00:00Z");
    deliver(
        db,
        s,
        &Stub::default(),
        &received("c0", t("2026-02-20T10:00:00Z"), "chat", MAYA),
        then,
    );
    deliver(
        db,
        s,
        &Stub::default(),
        &received("e0", t("2026-02-25T10:00:00Z"), "mail", MAYA),
        then,
    );
}

#[test]
fn silence_settles_only_once_every_carrier_is_read_past_the_due_time() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("silence");
    maya_wrote_by_chat_and_mail(&db, &s);

    let (opened, _) = deliver(
        &db,
        &s,
        &Stub::saying(0.5),
        &sent("m1", mon("10:00"), "chat", MAYA),
        mon("10:00"),
    );
    assert_eq!(
        opened[0].forecast.question.carriers,
        vec![SourceId::new("chat"), SourceId::new("mail")]
    );

    read_to(&db, "chat", mon("15:00"), mon("15:00"));
    let settled = s.settle(&db.db, mon("15:00")).unwrap();
    assert_eq!(
        (settled.resolved, settled.open),
        (0, 1),
        "mail is not read past 14:00"
    );

    read_to(&db, "mail", mon("15:30"), mon("15:30"));
    let settled = s.settle(&db.db, mon("15:30")).unwrap();
    assert_eq!((settled.resolved, settled.scored), (1, 1));
    assert_eq!(ledger(&db).rows()[0].status, no());
}

#[test]
fn a_source_quiet_for_90_days_is_not_waited_for() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("quiet-source");
    let then = t("2026-03-01T12:00:00Z");
    // 102 days before the stimulus.
    deliver(
        &db,
        &s,
        &Stub::default(),
        &received("e-old", t("2025-11-20T10:00:00Z"), "mail", MAYA),
        then,
    );
    deliver(
        &db,
        &s,
        &Stub::default(),
        &received("c0", t("2026-02-20T10:00:00Z"), "chat", MAYA),
        then,
    );

    let (opened, _) = deliver(
        &db,
        &s,
        &Stub::saying(0.5),
        &sent("m1", mon("10:00"), "chat", MAYA),
        mon("10:00"),
    );
    assert_eq!(
        opened[0].forecast.question.carriers,
        vec![SourceId::new("chat")]
    );
    read_to(&db, "chat", mon("15:00"), mon("15:00"));
    assert_eq!(s.settle(&db.db, mon("15:00")).unwrap().resolved, 1);
}

#[test]
fn after_seven_days_of_grace_an_unreadable_window_is_void_not_observable() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("grace");
    maya_wrote_by_chat_and_mail(&db, &s);
    deliver(
        &db,
        &s,
        &Stub::saying(0.5),
        &sent("m1", mon("10:00"), "chat", MAYA),
        mon("10:00"),
    );

    // Chat is read on; mail never is.
    let grace_ends = t("2026-03-09T14:00:00Z");
    read_to(&db, "chat", grace_ends, grace_ends);
    assert_eq!(s.settle(&db.db, grace_ends).unwrap().voided, 0);
    let after = grace_ends.plus(kernel::nouns::Span(1));
    let settled = s.settle(&db.db, after).unwrap();
    assert_eq!((settled.voided, settled.scored), (1, 0));

    let l = ledger(&db);
    assert_eq!(l.rows()[0].status, Status::Void(VoidReason::NotObservable));
    let voids = l.voids();
    assert_eq!(voids.len(), 1);
    assert_eq!(voids[0].named, "not observable");
}

#[test]
fn late_evidence_adds_a_correction_row_that_replaces_the_earlier_one_in_every_score() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("correction");
    let then = t("2026-03-01T12:00:00Z");
    deliver(
        &db,
        &s,
        &Stub::default(),
        &received("c0", t("2026-02-20T10:00:00Z"), "chat", MAYA),
        then,
    );

    let (opened, _) = deliver(
        &db,
        &s,
        &Stub::saying(0.8),
        &sent("m1", mon("10:00"), "chat", MAYA),
        mon("10:00"),
    );
    read_to(&db, "chat", mon("15:00"), mon("15:00"));
    assert_eq!(s.settle(&db.db, mon("15:00")).unwrap().resolved, 1);

    // At 16:00 a text she sent at 13:00 is read: she did reply in time.
    let (_, settled) = deliver(
        &db,
        &s,
        &Stub::default(),
        &received("sms1", mon("13:00"), "sms", MAYA),
        mon("16:00"),
    );
    assert_eq!((settled.corrected, settled.scored), (1, 1));

    // The first row stays.
    let rows = ledger_rows(&db);
    let first = rows.iter().find_map(|r| match r {
        Row::Resolution(r) => Some(r.clone()),
        _ => None,
    });
    assert_eq!(
        first.unwrap().found,
        Resolved::Value(Value::Text("no".into()))
    );

    let l = ledger(&db);
    let row = &l.rows()[0];
    assert_eq!(row.status, yes());
    assert_eq!(row.corrections, 1);
    assert_eq!(row.cites, vec![EventId::new("sms1")]);
    let yes_score = kernel::ledger::brier(
        &BTreeMap::from([("yes".into(), 0.8), ("no".into(), 0.2)]),
        "yes",
    );
    assert!(
        (row.score.as_ref().unwrap().as_number().unwrap() - yes_score).abs() < 1e-12,
        "the correction's score"
    );

    let corrections = l.corrections();
    assert_eq!(corrections.len(), 1);
    assert_eq!(
        corrections[0].was,
        Resolved::Value(Value::Text("no".into()))
    );
    assert_eq!(
        corrections[0].now,
        Resolved::Value(Value::Text("yes".into()))
    );

    let record = l
        .track_record(&opened[0].forecast.frame.setup.digest())
        .unwrap();
    assert!(
        (record.score.as_ref().unwrap().as_number().unwrap() - yes_score).abs() < 1e-12,
        "and in the track record"
    );
}

#[test]
fn an_earlier_reply_revises_the_citation_only_once_even_when_the_times_tie() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("earlier-reply");
    let (opened, _) = deliver(
        &db,
        &s,
        &Stub::saying(0.62),
        &sent("send", mon("10:00"), "chat", MAYA),
        mon("10:00"),
    );
    let id = &opened[0].forecast.id;
    let reply = |key, at, now| {
        deliver(
            &db,
            &s,
            &Stub::default(),
            &received(key, at, "chat", MAYA),
            now,
        )
        .1
    };
    reply("noon", mon("12:00"), mon("12:00"));
    let before = ledger(&db);
    let original = before.current(id).unwrap();
    assert_eq!(original.cites, [EventId::new("noon")]);

    // A new citation must not move the score into a new reporting period.
    let now = mon("12:00").plus(days(31));
    let earlier = reply("b", mon("10:15"), now);
    assert_eq!((earlier.corrected, earlier.scored), (1, 0));
    let tied = reply("a", mon("10:15"), now);
    assert_eq!((tied.corrected, tied.scored), (1, 0));
    let after = ledger(&db);
    let rows = after.settlements(id);
    assert_eq!(rows.len(), 3);
    assert_eq!(&rows[0], original);
    assert_eq!(rows[1].cites, [EventId::new("b")]);
    assert_eq!(rows[2].cites, [EventId::new("a")]);
    for pair in rows.windows(2) {
        assert_eq!(pair[1].replaces.as_ref(), Some(&pair[0].id));
        assert_eq!(pair[1].found, pair[0].found);
        assert_eq!(after.score_of(&pair[1].id), before.score_of(&original.id));
    }
    assert_eq!(after.rows()[0].cites, rows[2].cites);
    assert_eq!(after.track_records(), before.track_records());
    assert_eq!(after.summary(now, 30), before.summary(now, 30));
    assert_eq!(
        Ledger::read(&db.db, mon("12:00")).unwrap().current(id),
        Some(original)
    );

    let audit = ledger_rows(&db);
    assert_eq!(
        audit.iter().filter(|r| matches!(r, Row::Score(_))).count(),
        1
    );
    assert_eq!(reply("c", mon("10:15"), now).corrected, 0);
    assert_eq!(reply("a", mon("10:15"), now).corrected, 0);
    assert_eq!(s.settle(&db.db, now.plus(hours(1))).unwrap().corrected, 0);
    assert_eq!(ledger_rows(&db), audit);
}

#[test]
fn every_void_carries_a_listed_reason() {
    assert_eq!(void_named(&VoidReason::NotTaken), "not taken");
    assert_eq!(void_named(&VoidReason::NotObservable), "not observable");
    assert_eq!(void_named(&VoidReason::Unanswered), "unanswered");
    assert_eq!(void_named(&VoidReason::Erased), "erased");
    assert_eq!(
        void_named(&VoidReason::Condition("test/away".into())),
        "question's own void condition (test/away)"
    );

    // The question's own condition, through the reply observer.
    let mut world = world();
    world
        .schema
        .questions
        .get_mut(&QuestionTemplateId::new(CHAT_REPLY))
        .unwrap()
        .void_if = vec![VoidIf {
        event: EventType::new("test/away"),
    }];
    let s = scoring(&world);
    let db = Folder::new("void-condition");
    deliver(
        &db,
        &s,
        &Stub::saying(0.5),
        &sent("m1", mon("10:00"), "chat", MAYA),
        mon("10:00"),
    );
    let mut away = received("away", mon("11:00"), "calendar", MAYA);
    away.kind = EventType::new("test/away");
    away.entities = vec![EntityId::new(MAYA)];
    let (_, settled) = deliver(&db, &s, &Stub::default(), &away, mon("11:00"));
    assert_eq!(settled.voided, 1);
    let voids = ledger(&db).voids();
    assert_eq!(voids[0].reason, VoidReason::Condition("test/away".into()));
    assert_eq!(voids[0].named, "question's own void condition (test/away)");
}

/// One run of the same story, with or without simulated and proposed replies stored.
fn story(with_runs: bool) -> Vec<Row> {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new(if with_runs {
        "with-runs"
    } else {
        "without-runs"
    });
    maya_wrote_by_chat_and_mail(&db, &s);
    deliver(
        &db,
        &s,
        &Stub::saying(0.4),
        &sent("m1", mon("10:00"), "chat", MAYA),
        mon("10:00"),
    );
    deliver(
        &db,
        &s,
        &Stub::saying(0.4),
        &sent("m2", mon("10:30"), "mail", DAN),
        mon("10:30"),
    );
    if with_runs {
        let reply: Event = received("sim-1", mon("11:00"), "chat", MAYA);
        db.append(LogId::Simulated, mon("11:00"), &[Row::Event(reply)], None)
            .unwrap();
        let draft: Event = received("draft-1", mon("11:00"), "mail", DAN);
        db.append(LogId::Proposed, mon("11:00"), &[Row::Event(draft)], None)
            .unwrap();
    }
    for now in [mon("15:00"), t("2026-03-05T12:00:00Z")] {
        read_to(&db, "chat", now, now);
        read_to(&db, "mail", now, now);
        s.settle(&db.db, now).unwrap();
    }
    ledger_rows(&db)
}

#[test]
fn settling_gives_the_same_result_with_simulated_and_proposed_events_in_the_store() {
    let without = story(false);
    let scores = without
        .iter()
        .filter(|r| matches!(r, Row::Score(_)))
        .count();
    assert_eq!(scores, 2, "both settle, as silence");
    assert_eq!(story(true), without);
}

#[test]
fn the_ledger_lists_newest_first_and_its_header_counts_the_period() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("views");
    deliver(
        &db,
        &s,
        &Stub::saying(0.6),
        &sent("m1", mon("10:00"), "chat", MAYA),
        mon("10:00"),
    );
    deliver(
        &db,
        &s,
        &Stub::saying(0.6),
        &sent("m2", mon("11:00"), "chat", DAN),
        mon("11:00"),
    );
    deliver(
        &db,
        &s,
        &Stub::saying(0.6),
        &received("r1", mon("12:00"), "chat", MAYA),
        mon("12:00"),
    );
    deliver(
        &db,
        &s,
        &Stub::saying(0.6),
        &sent("m3", mon("12:30"), "mail", PRIYA),
        mon("12:30"),
    );

    let l = ledger(&db);
    let rows = l.rows();
    let subjects: Vec<&str> = rows.iter().map(|r| r.subject.as_str()).collect();
    assert_eq!(subjects, [PRIYA, DAN, MAYA]);
    let summary = l.summary(mon("12:30"), 7);
    assert_eq!(summary.open, 2);
    assert_eq!(summary.next_due, Some(mon("15:00")), "Dan's chat window");
    assert_eq!((summary.scored, summary.shadow, summary.other), (1, 1, 0));
    let maya = &l.rows()[2];
    assert_eq!(maya.baselines.len(), 3);
    assert_eq!(summary.score.map(kernel::ledger::Loss::Number), maya.score);
    assert_eq!(
        summary
            .best_baseline
            .map(|(name, v)| (name, kernel::ledger::Loss::Number(v))),
        maya.best_baseline
    );
    // Out of the period, nothing scored.
    assert_eq!(l.summary(t("2026-03-20T12:00:00Z"), 7).scored, 0);
}
