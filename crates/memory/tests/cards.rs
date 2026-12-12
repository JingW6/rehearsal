//! Cards and stated goals (Builds 7, 13, 16): a card is versioned database rows with a
//! Markdown export on request; a row names a situation, a behaviour, a count and dates,
//! or it is not saved; a goal is kept only as the person stated it, with its quote.

mod support;

use kernel::nouns::BeliefState;
use memory::card::Evidence;
use memory::{CardRow, Goal, Memory, MemoryError};
use store::Db;
use support::*;

fn with_beliefs(name: &str) -> Db {
    let db = folder(name);
    let memory = Memory::open(&db).unwrap();
    let at = t("2026-10-01T09:00:00Z");
    memory
        .store_episode(
            &episode(
                "ep-1",
                "t1",
                &[MAYA],
                vec![
                    line(
                        "m1",
                        at,
                        MAYA,
                        "Flag it the day you know, even if the plan isn't ready.",
                    ),
                    line(
                        "m2",
                        at.plus(hours(1)),
                        MAYA,
                        "The 19th is the one date I can't move.",
                    ),
                ],
                0.8,
            ),
            at,
        )
        .unwrap();
    db
}

#[test]
fn card_evidence_keeps_the_first_import_for_each_source_record() {
    use kernel::api::{Cursor, LogId, Row, Store};
    use kernel::nouns::{Event, SourceId};
    let db = folder("card-clocks");
    let memory = Memory::open(&db).unwrap();
    let written = t("2026-01-01T09:00:00Z");
    let first = written.plus(days(5));
    let later = first.plus(days(20));
    let imported = written.plus(days(1));
    let mut event = Event::draft("message", written, vec![e(MAYA)], Default::default());
    event.id = r("c");
    event.recorded_at = imported;
    let cursor = Cursor {
        source: SourceId::new("mail"),
        position: "1".into(),
        watermark: imported,
    };
    db.append(
        LogId::Observed,
        imported,
        &[Row::Event(event)],
        Some(&cursor),
    )
    .unwrap();
    let a = line("a", written, MAYA, "Please keep Friday free.");
    let b = line("b", written, MAYA, "Move the launch to Monday.");
    memory
        .store_episode(&episode("one", "t", &[MAYA], vec![a.clone()], 0.5), first)
        .unwrap();
    let c = line("c", written, MAYA, "Send a separate agenda.");
    memory
        .store_episode(&episode("two", "t", &[MAYA], vec![b, a, c], 0.5), later)
        .unwrap();
    let sources = [
        (r("b"), written),
        (r("a"), written),
        (r("a"), written),
        (r("c"), written),
    ];
    let evidence = memory.card_evidence(&e(MAYA), &sources).unwrap();
    assert_eq!(
        evidence,
        [
            Evidence {
                record: r("a"),
                at: written,
                recorded_at: first
            },
            Evidence {
                record: r("b"),
                at: written,
                recorded_at: later
            },
            Evidence {
                record: r("c"),
                at: written,
                recorded_at: imported
            },
        ]
    );
    // A missing or mismatched pointer must never silently lose a date.
    for bad in [(r("missing"), written), (r("a"), later)] {
        assert!(memory.card_evidence(&e(MAYA), &[bad]).is_err());
    }
    assert!(memory.card_evidence(&e(TOMAS), &sources).is_err());
}

#[test]
fn a_card_is_versioned_rows_with_a_markdown_export_on_request() {
    let db = with_beliefs("cards");
    let memory = Memory::open(&db).unwrap();
    let b = memory
        .propose(
            &claim(
                MAYA,
                "a date is at risk",
                "wants to hear the same day, in writing",
            ),
            &[r("m1")],
            t("2026-10-01T10:00:00Z"),
        )
        .unwrap();
    let mut row = memory.row_of(&b, t("2026-10-01T10:00:00Z")).unwrap();
    assert_eq!(
        (row.count, row.first, row.last),
        (1, t("2026-10-01T09:00:00Z"), t("2026-10-01T09:00:00Z"))
    );

    let v1 = memory
        .write_card(
            &e(MAYA),
            vec![row.clone()],
            "first card",
            t("2026-10-02T09:00:00Z"),
        )
        .unwrap();
    assert_eq!((v1.version, v1.dropped.len()), (1, 0));
    row.confidence = 0.62;
    let v2 = memory
        .write_card(
            &e(MAYA),
            vec![row.clone()],
            "a step",
            t("2026-10-09T09:00:00Z"),
        )
        .unwrap();
    assert_eq!(v2.version, 2);

    // Both versions are kept, each as it was written; the card as of a time is the
    // version stored by then.
    let versions = memory.cards(&e(MAYA)).unwrap();
    assert_eq!(
        versions.iter().map(|c| c.version).collect::<Vec<_>>(),
        [1, 2]
    );
    assert!((versions[0].rows[0].confidence - 0.50).abs() < 1e-9);
    assert_eq!(versions[1].reason, "a step");
    let then = memory
        .card(&e(MAYA), t("2026-10-05T00:00:00Z"))
        .unwrap()
        .unwrap();
    assert_eq!(then.version, 1);
    assert!(
        memory
            .card(&e(MAYA), t("2026-10-01T00:00:00Z"))
            .unwrap()
            .is_none()
    );

    // Markdown, on request, from a stored version.
    let md = memory.markdown(&e(MAYA), 2).unwrap();
    assert!(md.starts_with("# person/maya · card v2\n"), "{md}");
    assert!(md.contains("| a date is at risk | wants to hear the same day, in writing | 0.62 | 1 for, 0 against | 1 Oct 2026 | 1 Oct 2026 | candidate |"), "{md}");
    assert!(matches!(
        memory.markdown(&e(MAYA), 3),
        Err(MemoryError::Invalid(_))
    ));
}

#[test]
fn a_row_without_a_situation_behaviour_count_or_dates_or_that_fits_anyone_is_not_saved() {
    let db = with_beliefs("rows");
    let memory = Memory::open(&db).unwrap();
    let b = memory
        .propose(
            &claim(MAYA, "a date is at risk", "wants to hear the same day"),
            &[r("m1")],
            t("2026-10-01T10:00:00Z"),
        )
        .unwrap();
    let good = memory.row_of(&b, t("2026-10-01T10:00:00Z")).unwrap();
    let bad = |f: &dyn Fn(&mut CardRow)| {
        let mut row = good.clone();
        f(&mut row);
        row
    };
    let rows = vec![
        good.clone(),
        bad(&|r| r.situation = "in general".into()),
        bad(&|r| r.behaviour = "is difficult".into()),
        bad(&|r| r.behaviour = "might push back".into()),
        bad(&|r| r.count = 0),
        bad(&|r| r.last = t("2026-09-01T00:00:00Z")),
    ];
    let written = memory
        .write_card(&e(MAYA), rows, "edit", t("2026-10-02T09:00:00Z"))
        .unwrap();
    assert_eq!(written.dropped.len(), 5, "{:?}", written.dropped);
    let card = memory
        .card(&e(MAYA), t("2026-10-03T00:00:00Z"))
        .unwrap()
        .unwrap();
    assert_eq!(card.rows, vec![good]);
}

#[test]
fn a_stated_goal_is_a_dated_row_with_its_quote_and_none_is_inferred() {
    let db = with_beliefs("goals");
    let memory = Memory::open(&db).unwrap();
    let goal = Goal {
        about: e(MAYA),
        goal: "Hold the customer-facing date".into(),
        quote: "The 19th is the one date I can't move.".into(),
        record: r("m2"),
        said_at: t("2026-10-01T10:00:00Z"),
    };
    memory.state_goal(&goal, t("2026-10-02T09:00:00Z")).unwrap();

    // A quote that is not her words in that record is refused: nothing is inferred.
    let paraphrase = Goal {
        quote: "She wants to keep the date.".into(),
        ..goal.clone()
    };
    assert!(matches!(
        memory.state_goal(&paraphrase, t("2026-10-02T09:00:00Z")),
        Err(MemoryError::Refused(_))
    ));
    let my_words = Goal {
        record: r("nowhere"),
        ..goal.clone()
    };
    assert!(matches!(
        memory.state_goal(&my_words, t("2026-10-02T09:00:00Z")),
        Err(MemoryError::Refused(_))
    ));
    let empty = Goal {
        quote: String::new(),
        ..goal.clone()
    };
    assert!(matches!(
        memory.state_goal(&empty, t("2026-10-02T09:00:00Z")),
        Err(MemoryError::Refused(_))
    ));
    // A record by someone else is not her stating it.
    let theirs = Goal {
        record: r("m3"),
        quote: "We can move the 19th.".into(),
        ..goal.clone()
    };
    memory
        .store_episode(
            &episode(
                "ep-2",
                "t2",
                &[MAYA],
                vec![line(
                    "m3",
                    t("2026-10-03T09:00:00Z"),
                    "me",
                    "We can move the 19th.",
                )],
                0.2,
            ),
            t("2026-10-03T09:00:00Z"),
        )
        .unwrap();
    assert!(matches!(
        memory.state_goal(&theirs, t("2026-10-03T10:00:00Z")),
        Err(MemoryError::Refused(_))
    ));

    assert_eq!(
        memory.goals(&e(MAYA), t("2026-10-03T10:00:00Z")).unwrap(),
        vec![goal.clone()]
    );
    assert!(
        memory
            .goals(&e(MAYA), t("2026-10-01T12:00:00Z"))
            .unwrap()
            .is_empty(),
        "stored on 2 Oct"
    );
    // The card carries the goals stated by its time, and the export shows the quote.
    let b = memory
        .propose(
            &claim(MAYA, "a date is at risk", "wants to hear the same day"),
            &[r("m1")],
            t("2026-10-03T10:00:00Z"),
        )
        .unwrap();
    let row = memory.row_of(&b, t("2026-10-03T10:00:00Z")).unwrap();
    assert_eq!(row.state, BeliefState::Candidate);
    memory
        .write_card(&e(MAYA), vec![row], "with goals", t("2026-10-04T09:00:00Z"))
        .unwrap();
    let card = memory
        .card(&e(MAYA), t("2026-10-05T00:00:00Z"))
        .unwrap()
        .unwrap();
    assert_eq!(card.goals, vec![goal]);
    let md = memory.markdown(&e(MAYA), card.version).unwrap();
    assert!(
        md.contains("“The 19th is the one date I can't move.” (1 Oct 2026, record m2)"),
        "{md}"
    );
}
