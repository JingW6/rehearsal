//! Issue #52: a reply settles a forecast only in the conversation the request opened it
//! in (design §07 step 2, "first msg from maya in thread th_2291").
//!
//! The question carries the record that opened it and its conversation, and the reply
//! observer applies the same rule when it settles, corrects and reads a simulated run.
//! A message's conversation is its thread and every thread above it: a mail importer
//! that finds no References header names the message it answers as the thread, so the
//! observer follows that line back through the records it knows.
//!
//! Every name, address and id here is invented.

mod support;

use kernel::api::{self, LogId, Row, Store};
use kernel::engine::Frame;
use kernel::ledger::{Forecast, Origin, SetupKey};
use kernel::nouns::{EntityId, Event, EventId, QuestionTemplateId, Time, Value};
use scoring::ledger::{ForecastRow, Ledger, Status};
use support::*;

const M1: &str = "<m1.maya@example.org>";
const S1: &str = "<s1.you@example.org>";
const LUNCH: &str = "<lunch.maya@example.org>";
const M2: &str = "<m2.maya@example.org>";

/// A mail message as the importer stores it: known at its source as `native`, in the
/// thread `thread`.
fn mail(mut e: Event, native: &str, thread: &str) -> Event {
    e.fields.insert("seen_via".into(), seen_via("mail", native));
    e.fields
        .insert("thread_id".into(), Value::Text(thread.to_owned()));
    e
}

fn rows(db: &Folder) -> Vec<ForecastRow> {
    Ledger::read(&db.db, Time::LATEST).unwrap().rows()
}

/// The forecast about `who` opened at `opened`.
fn row(db: &Folder, who: &str, opened: Time) -> ForecastRow {
    rows(db)
        .into_iter()
        .find(|r| r.subject.as_str() == who && r.opened == opened)
        .unwrap_or_else(|| panic!("no forecast about {who} opened at {opened}"))
}

fn yes() -> Status {
    Status::Value(Value::Text("yes".into()))
}

fn no() -> Status {
    Status::Value(Value::Text("no".into()))
}

fn cites(ids: &[&str]) -> Vec<EventId> {
    ids.iter().map(|id| EventId::new(*id)).collect()
}

/// The question text each forecast is stored with.
fn stored_questions(db: &Folder) -> Vec<String> {
    db.read_sql(|c| {
        let mut q = c.prepare("SELECT question FROM forecasts ORDER BY seq")?;
        let found = q.query_map([], |r| r.get::<_, String>(0))?;
        found.collect()
    })
    .unwrap()
}

#[test]
fn a_message_in_another_conversation_leaves_the_request_open() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("conversation-other");
    let stub = Stub::saying(0.6);
    // Maya's draft, and your request in its thread: In-Reply-To her draft.
    deliver(
        &db,
        &s,
        &stub,
        &mail(received("m1", mon("09:00"), "mail", MAYA), M1, M1),
        mon("09:00"),
    );
    let (opened, _) = deliver(
        &db,
        &s,
        &stub,
        &mail(sent("s1", mon("10:00"), "mail", MAYA), S1, M1),
        mon("10:00"),
    );
    assert_eq!(opened.len(), 1);
    assert_eq!(
        opened[0].forecast.question.stimulus,
        Some(EventId::new("s1")),
        "the question names the record that opened it"
    );
    assert!(!opened[0].forecast.question.conversation.is_empty());

    // Fifteen minutes later, her lunch order: a conversation of its own.
    deliver(
        &db,
        &s,
        &stub,
        &mail(received("lunch", mon("10:15"), "mail", MAYA), LUNCH, LUNCH),
        mon("10:15"),
    );
    let request = row(&db, MAYA, mon("10:00"));
    assert_eq!(request.status, Status::Open, "{request:#?}");

    // Her answer: In-Reply-To your request and no References, so its thread is the
    // request itself, not the draft's.
    deliver(
        &db,
        &s,
        &stub,
        &mail(received("m2", mon("12:00"), "mail", MAYA), M2, S1),
        mon("12:00"),
    );
    let request = row(&db, MAYA, mon("10:00"));
    assert_eq!(request.status, yes());
    assert_eq!(request.cites, cites(&["m2"]));
    assert_eq!(request.corrections, 0);
}

#[test]
fn two_requests_to_one_person_in_two_conversations_settle_apart() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("conversation-two");
    let stub = Stub::saying(0.6);
    deliver(
        &db,
        &s,
        &stub,
        &mail(sent("a", mon("10:00"), "mail", MAYA), "<a@x>", "<a@x>"),
        mon("10:00"),
    );
    deliver(
        &db,
        &s,
        &stub,
        &mail(sent("b", mon("11:00"), "mail", MAYA), "<b@x>", "<b@x>"),
        mon("11:00"),
    );
    // She answers the second only.
    deliver(
        &db,
        &s,
        &stub,
        &mail(
            received("rb", mon("11:30"), "mail", MAYA),
            "<rb@x>",
            "<b@x>",
        ),
        mon("11:30"),
    );
    assert_eq!(row(&db, MAYA, mon("10:00")).status, Status::Open);
    let second = row(&db, MAYA, mon("11:00"));
    assert_eq!(second.status, yes());
    assert_eq!(second.cites, cites(&["rb"]));

    // Mail read past the first one's two working days: it was not answered.
    read_to(
        &db,
        "mail",
        t("2026-03-04T10:30:00Z"),
        t("2026-03-04T10:30:00Z"),
    );
    s.settle(&db.db, t("2026-03-04T10:30:00Z")).unwrap();
    assert_eq!(row(&db, MAYA, mon("10:00")).status, no());
    let second = row(&db, MAYA, mon("11:00"));
    assert_eq!((second.status, second.corrections), (yes(), 0));
}

#[test]
fn late_evidence_corrects_a_silence_only_from_the_conversation() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("conversation-late");
    let stub = Stub::saying(0.6);
    deliver(
        &db,
        &s,
        &stub,
        &mail(sent("s1", mon("10:00"), "mail", MAYA), S1, S1),
        mon("10:00"),
    );
    let read = t("2026-03-04T10:30:00Z");
    read_to(&db, "mail", read, read);
    s.settle(&db.db, read).unwrap();
    assert_eq!(row(&db, MAYA, mon("10:00")).status, no());

    // A later archive brings her lunch order from Monday morning: not an answer.
    deliver(
        &db,
        &s,
        &stub,
        &mail(received("lunch", mon("10:15"), "mail", MAYA), LUNCH, LUNCH),
        t("2026-03-04T11:00:00Z"),
    );
    let request = row(&db, MAYA, mon("10:00"));
    assert_eq!((request.status, request.corrections), (no(), 0));

    // Another brings her answer from Monday noon: it corrects the silence.
    deliver(
        &db,
        &s,
        &stub,
        &mail(received("m2", mon("12:00"), "mail", MAYA), M2, S1),
        t("2026-03-04T11:30:00Z"),
    );
    let request = row(&db, MAYA, mon("10:00"));
    assert_eq!(
        (request.status, request.cites, request.corrections),
        (yes(), cites(&["m2"]), 1)
    );
}

#[test]
fn an_answer_to_another_message_of_the_conversation_follows_the_parent_chain() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("conversation-chain");
    let stub = Stub::saying(0.6);
    deliver(
        &db,
        &s,
        &stub,
        &mail(sent_to("s1", mon("10:00"), "mail", &[MAYA, DAN]), S1, S1),
        mon("10:00"),
    );
    // Dan answers you; Maya answers Dan.
    deliver(
        &db,
        &s,
        &stub,
        &mail(received("d1", mon("10:30"), "mail", DAN), "<d1@x>", S1),
        mon("10:30"),
    );
    deliver(
        &db,
        &s,
        &stub,
        &mail(received("m2", mon("11:00"), "mail", MAYA), M2, "<d1@x>"),
        mon("11:00"),
    );
    let maya = row(&db, MAYA, mon("10:00"));
    assert_eq!((maya.status, maya.cites), (yes(), cites(&["m2"])));
    let dan = row(&db, DAN, mon("10:00"));
    assert_eq!((dan.status, dan.cites), (yes(), cites(&["d1"])));
}

#[test]
fn an_older_message_stored_after_the_request_still_joins_its_line_back() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("conversation-ancestor");
    let stub = Stub::saying(0.6);
    // Your request answers a message of Maya's that is not stored yet.
    deliver(
        &db,
        &s,
        &stub,
        &mail(sent("s1", mon("10:00"), "mail", MAYA), S1, M1),
        mon("10:00"),
    );
    // An older archive brings it: it was itself in a thread that began before it.
    deliver(
        &db,
        &s,
        &stub,
        &mail(
            received("m1", t("2026-02-27T09:00:00Z"), "mail", MAYA),
            M1,
            "<root@x>",
        ),
        mon("10:30"),
    );
    // Her answer names the thread by its first message, as References does.
    deliver(
        &db,
        &s,
        &stub,
        &mail(received("m2", mon("12:00"), "mail", MAYA), M2, "<root@x>"),
        mon("12:00"),
    );
    let request = row(&db, MAYA, mon("10:00"));
    assert_eq!((request.status, request.cites), (yes(), cites(&["m2"])));
}

// ---------------------------------------------------------------------------
// Fallbacks

#[test]
fn a_request_on_a_channel_with_no_thread_is_answered_by_any_message_from_the_person() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("conversation-threadless");
    let stub = Stub::saying(0.6);
    let (opened, _) = deliver(
        &db,
        &s,
        &stub,
        &mail(sent("s1", mon("10:00"), "chat", MAYA), "c-1", ""),
        mon("10:00"),
    );
    assert!(opened[0].forecast.question.conversation.is_empty());
    deliver(
        &db,
        &s,
        &stub,
        &mail(
            received("c2", mon("10:30"), "chat", MAYA),
            "c-2",
            "elsewhere",
        ),
        mon("10:30"),
    );
    let request = row(&db, MAYA, mon("10:00"));
    assert_eq!((request.status, request.cites), (yes(), cites(&["c2"])));
}

#[test]
fn a_message_that_names_no_thread_does_not_answer_a_request_that_names_one() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("conversation-unplaced");
    let stub = Stub::saying(0.6);
    deliver(
        &db,
        &s,
        &stub,
        &mail(sent("s1", mon("10:00"), "mail", MAYA), S1, S1),
        mon("10:00"),
    );
    deliver(
        &db,
        &s,
        &stub,
        &mail(received("x", mon("10:30"), "mail", MAYA), "<x@x>", ""),
        mon("10:30"),
    );
    assert_eq!(row(&db, MAYA, mon("10:00")).status, Status::Open);
}

#[test]
fn a_question_kept_before_conversations_settles_by_sender_and_time() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("conversation-old");
    // A forecast as it was committed before questions carried their conversation.
    let template = QuestionTemplateId::new(EMAIL_REPLY);
    let opened = mon("10:00");
    let question = world.schema.questions[&template].fill(EntityId::new(MAYA), opened, vec![]);
    assert_eq!(
        (&question.stimulus, question.conversation.len()),
        (&None, 0)
    );
    let frame = Frame {
        as_of: opened,
        recorded_at: opened,
        horizon: question.due,
        seed: 1,
        setup: SetupKey::for_template(&world.schema, &template, &s.observer_keys, None, None)
            .unwrap(),
    };
    let f = Forecast::new(question, frame, yes_no(0.6), Origin::Shadow, opened);
    api::commit(&db.db, &f, &*s.observers()).unwrap();
    let stored = stored_questions(&db);
    assert!(
        !stored[0].contains("stimulus") && !stored[0].contains("conversation"),
        "a question without them is stored as it was: {}",
        stored[0]
    );

    deliver(
        &db,
        &s,
        &Stub::default(),
        &mail(received("x", mon("10:15"), "mail", MAYA), LUNCH, LUNCH),
        mon("10:15"),
    );
    let request = row(&db, MAYA, opened);
    assert_eq!((request.status, request.cites), (yes(), cites(&["x"])));
}

// ---------------------------------------------------------------------------
// Erasure

#[test]
fn the_conversation_outlives_the_erasure_of_the_request_and_keeps_none_of_its_ids() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("conversation-erased");
    let stub = Stub::saying(0.6);
    deliver(
        &db,
        &s,
        &stub,
        &mail(received("m1", mon("09:00"), "mail", MAYA), M1, M1),
        mon("09:00"),
    );
    // Your request to Maya and Dan names Dan.
    let mut request = mail(sent_to("s1", mon("10:00"), "mail", &[MAYA, DAN]), S1, M1);
    request.entities = vec![EntityId::new(DAN)];
    let (opened, _) = deliver(&db, &s, &stub, &request, mon("10:00"));
    assert_eq!(opened.len(), 2);

    // Forget Dan: the request's content goes with him.
    db.erase(&store::Target::Entity(EntityId::new(DAN)))
        .unwrap();
    let stored = db
        .read(
            LogId::Observed,
            &kernel::api::Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap();
    assert!(stored.rows.iter().any(|r| matches!(
        r,
        Row::Event(e) if e.id.as_str() == "s1" && e.erased && e.fields.is_empty()
    )));

    // Maya's question still knows its conversation.
    deliver(
        &db,
        &s,
        &stub,
        &mail(received("lunch", mon("10:15"), "mail", MAYA), LUNCH, LUNCH),
        mon("10:15"),
    );
    assert_eq!(row(&db, MAYA, mon("10:00")).status, Status::Open);
    deliver(
        &db,
        &s,
        &stub,
        &mail(received("m2", mon("12:00"), "mail", MAYA), M2, S1),
        mon("12:00"),
    );
    let maya = row(&db, MAYA, mon("10:00"));
    assert_eq!((maya.status, maya.cites), (yes(), cites(&["m2"])));

    // What the stored questions keep of the conversation are digests: no message id,
    // thread or address can be read back from them.
    let questions = stored_questions(&db);
    assert_eq!(questions.len(), 2);
    for q in &questions {
        assert!(!q.contains("example.org"), "{q}");
        let json: serde_json::Value = serde_json::from_str(q).unwrap();
        let kept: Vec<&str> = json["conversation"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(!kept.is_empty());
        assert!(
            kept.iter()
                .all(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())),
            "{kept:?}"
        );
    }
}
