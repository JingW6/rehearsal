//! The card-edit gate (Build 5; done when 2 and 3): an edit memory proposed is replayed on
//! a held-out 30% of settled forecasts, never the ones that prompted it, and applied only
//! if it scores better; it is rolled back, to the exact previous card version, if it does
//! worse over the next 20 settled; a rolled-back edit needs 3 new records before it is
//! tried again.
//!
//! Maya has two beliefs: one you stated (the first card holds its row) and one drawn from
//! three records, which memory proposes to add. Ten forecasts about her settled; the
//! three whose outcomes moved the drawn belief, and one that cited it, prompted the edit.

mod support;

use std::cell::RefCell;

use kernel::ledger::Forecast;
use kernel::nouns::{BeliefId, EventId, ForecastId, Span, Time};
use kernel::questions::Distribution;
use learn::edit::EditRecord;
use learn::{CardReplay, Learn, Reviewed, Watched};
use memory::{CardRow, Citation, Edit, Memory, Outcome};
use store::Db;
use support::*;

const START: &str = "2026-10-01T09:00:00Z";

fn record(i: usize) -> String {
    format!("rec-{i}")
}

struct World {
    db: Db,
    /// The belief memory proposes to add.
    drawn: BeliefId,
    /// The belief you stated, on the first card.
    stated: BeliefId,
    /// The ten settled forecasts, in order.
    forecasts: Vec<Forecast>,
}

/// How the replay judges a card: with the drawn belief's row it gives "yes" this chance;
/// without it, an even chance. Every forecast here settles "yes". It keeps every forecast
/// it was asked about.
struct Replay<'a> {
    drawn: &'a BeliefId,
    with_row: f64,
    asked: RefCell<Vec<ForecastId>>,
}

impl<'a> Replay<'a> {
    fn new(drawn: &'a BeliefId, with_row: f64) -> Replay<'a> {
        Replay {
            drawn,
            with_row,
            asked: RefCell::default(),
        }
    }
}

impl CardReplay for Replay<'_> {
    fn replay(&self, rows: &[CardRow], f: &Forecast) -> Result<Distribution, String> {
        self.asked.borrow_mut().push(f.id.clone());
        let has = rows.iter().any(|r| r.belief == *self.drawn);
        Ok(yes_no(if has { self.with_row } else { 0.5 }))
    }
}

fn outcome(i: usize, forecast: &ForecastId) -> Outcome {
    Outcome {
        forecast: forecast.clone(),
        row: format!("row-{i}"),
        record: EventId::new(record(i)),
        thread: format!("thread-{i}"),
        at: t(START).plus(hours(i as i64)),
        observed: 0.5,
        stated: 0.5,
        situation: Vec::new(),
    }
}

/// Settled forecasts about Maya, committed and settled at `at`.
fn settle(db: &Db, at: Time, n: usize) -> Vec<Forecast> {
    let fs: Vec<Forecast> = (0..n)
        .map(|i| {
            forecast(
                REPLY,
                MAYA,
                at.plus(Span(-(i as i64) - 1)),
                at,
                yes_no(0.5),
                vec![],
            )
        })
        .collect();
    append(
        db,
        at,
        fs.iter().flat_map(|f| settled(f, yes(), at, &[])).collect(),
    );
    fs
}

fn world(name: &str) -> World {
    let db = folder(name);
    let memory = Memory::open(&db).unwrap();
    for i in 0..12 {
        let at = t(START).plus(hours(i as i64));
        memory
            .store_episode(
                &note(
                    &record(i),
                    &format!("thread-{i}"),
                    MAYA,
                    at,
                    "If the date moves, send me the plan in writing today.",
                ),
                at,
            )
            .unwrap();
    }
    let forecasts = settle(&db, t("2026-10-02T09:00:00Z"), 10);
    let stated = memory
        .state(
            &claim(MAYA, "a Friday request", "answers after the weekend"),
            t("2026-10-02T10:00:00Z"),
        )
        .unwrap();
    let drawn = memory
        .propose(
            &claim(
                MAYA,
                "a date is at risk",
                "asks for the plan in writing the same day",
            ),
            &[EventId::new(record(0))],
            t("2026-10-02T10:00:00Z"),
        )
        .unwrap();
    // Forecasts 0 to 2 settled the records that moved the drawn belief; forecast 3 cited
    // it.
    for (i, f) in forecasts.iter().take(3).enumerate() {
        memory
            .step(&drawn, &outcome(i, &f.id), t("2026-10-02T11:00:00Z"))
            .unwrap();
    }
    memory
        .cite(
            &forecasts[3].id,
            &Citation {
                belief: drawn.clone(),
                expects: "yes".into(),
                record: EventId::new(record(3)),
                thread: "thread-3".into(),
                at: t(START).plus(hours(3)),
                situation: Vec::new(),
            },
            t("2026-10-02T11:00:00Z"),
        )
        .unwrap();
    // The first card holds the stated row only.
    let rows: Vec<CardRow> = memory
        .rows_of(&e(MAYA), t("2026-10-02T12:00:00Z"))
        .unwrap()
        .into_iter()
        .filter(|r| r.belief == stated)
        .collect();
    assert_eq!(rows.len(), 1);
    memory
        .write_card(&e(MAYA), rows, "first card", t("2026-10-02T12:00:00Z"))
        .unwrap();
    World {
        db,
        drawn,
        stated,
        forecasts,
    }
}

impl World {
    fn learn(&self) -> Learn<'_> {
        Learn::open(&self.db).unwrap()
    }

    fn memory(&self) -> Memory<'_> {
        Memory::open(&self.db).unwrap()
    }

    /// Memory consolidates, and learn reviews what it proposed.
    fn review(&self, replay: &dyn CardReplay, at: &str) -> Vec<Reviewed> {
        self.memory().consolidate(t(at)).unwrap();
        self.learn()
            .review(&ledger(&self.db, t(at)), &e(MAYA), replay, t(at))
            .unwrap()
    }

    fn watch(&self, replay: &dyn CardReplay, at: &str) -> Option<Watched> {
        self.learn()
            .watch(&ledger(&self.db, t(at)), &e(MAYA), replay, t(at))
            .unwrap()
    }

    fn card_rows(&self, at: &str) -> Vec<CardRow> {
        self.memory().card(&e(MAYA), t(at)).unwrap().unwrap().rows
    }

    fn has_drawn(&self, at: &str) -> bool {
        self.card_rows(at).iter().any(|r| r.belief == self.drawn)
    }

    fn edits(&self) -> Vec<EditRecord> {
        self.learn().edits(&e(MAYA)).unwrap()
    }
}

fn applied(r: &[Reviewed]) -> Option<(u32, usize)> {
    r.iter().find_map(|r| match r {
        Reviewed::Applied {
            version, held_out, ..
        } => Some((*version, *held_out)),
        _ => None,
    })
}

#[test]
fn an_edit_that_scores_no_better_on_the_held_out_share_is_not_applied() {
    let w = world("edit-no-gain");
    let proposals = || w.memory().proposals(&e(MAYA)).unwrap();
    // The same chance with the row as without it: no gain.
    let reviewed = w.review(&Replay::new(&w.drawn, 0.5), "2026-10-03T02:00:00Z");
    assert!(
        matches!(&proposals()[..], [p] if matches!(&p.edit, Edit::Add(r) if r.belief == w.drawn))
    );
    assert!(
        matches!(&reviewed[..], [Reviewed::Rejected { why, .. }] if why.starts_with("no gain")),
        "{reviewed:?}"
    );
    assert!(!w.has_drawn("2026-10-03T02:00:00Z"));
    assert_eq!(w.memory().cards(&e(MAYA)).unwrap().len(), 1);
    assert_eq!(w.edits()[0].state, "rejected");
}

#[test]
fn an_edit_that_scores_better_on_the_held_out_share_is_applied_as_a_new_card_version() {
    let w = world("edit-gain");
    let reviewed = w.review(&Replay::new(&w.drawn, 0.9), "2026-10-03T02:00:00Z");
    // 30% of ten settled forecasts, rounded up.
    assert_eq!(applied(&reviewed), Some((2, 3)), "{reviewed:?}");
    assert!(w.has_drawn("2026-10-03T02:00:00Z"));
    let e = &w.edits()[0];
    assert_eq!(
        (e.state.as_str(), e.version, e.held_out.len()),
        ("applied", Some(2), 3)
    );
}

#[test]
fn the_gate_never_replays_the_forecasts_that_prompted_the_edit() {
    let w = world("edit-prompted");
    let replay = Replay::new(&w.drawn, 0.9);
    let reviewed = w.review(&replay, "2026-10-03T02:00:00Z");
    assert!(applied(&reviewed).is_some(), "{reviewed:?}");
    let prompted: Vec<&ForecastId> = w.forecasts[..4].iter().map(|f| &f.id).collect();
    let asked = replay.asked.borrow();
    assert!(!asked.is_empty());
    for id in asked.iter() {
        assert!(
            !prompted.contains(&id),
            "{id} prompted the edit and was replayed"
        );
    }
    for id in &w.edits()[0].held_out {
        assert!(
            !prompted.contains(&id),
            "{id} prompted the edit and was held out"
        );
    }
}

#[test]
fn a_rollback_restores_the_exact_previous_card_version() {
    let w = world("edit-rollback");
    assert!(applied(&w.review(&Replay::new(&w.drawn, 0.9), "2026-10-03T02:00:00Z")).is_some());
    // While the edit is watched, the stated belief moves: its row as held now is not the
    // row on the first card.
    w.memory()
        .step(
            &w.stated,
            &Outcome {
                observed: 1.0,
                ..outcome(11, &ForecastId::new("fc-other"))
            },
            t("2026-10-04T09:00:00Z"),
        )
        .unwrap();
    // Nineteen settle after it: not enough to judge.
    settle(&w.db, t("2026-10-05T09:00:00Z"), 19);
    let worse = Replay::new(&w.drawn, 0.1);
    assert_eq!(
        w.watch(&worse, "2026-10-05T10:00:00Z"),
        Some(Watched::Waiting {
            proposal: w.edits()[0].proposal.clone(),
            settled: 19
        })
    );
    settle(&w.db, t("2026-10-06T09:00:00Z"), 1);
    let watched = w.watch(&worse, "2026-10-06T10:00:00Z");
    assert!(
        matches!(watched, Some(Watched::RolledBack { restored: 3, .. })),
        "{watched:?}"
    );
    let cards = w.memory().cards(&e(MAYA)).unwrap();
    assert_eq!(cards.len(), 3);
    assert_eq!(
        cards[2].rows, cards[0].rows,
        "the rows of version 1, exactly"
    );
    assert_ne!(
        cards[2].rows,
        w.memory()
            .rows_of(&e(MAYA), t("2026-10-06T10:00:00Z"))
            .unwrap()
            .into_iter()
            .filter(|r| r.belief == w.stated)
            .collect::<Vec<_>>(),
        "not the rows as the beliefs stand now"
    );
    let e = &w.edits()[0];
    assert_eq!((e.state.as_str(), e.restored), ("rolled_back", Some(3)));
}

#[test]
fn an_edit_that_does_not_do_worse_over_the_next_twenty_settled_is_kept() {
    let w = world("edit-kept");
    let better = Replay::new(&w.drawn, 0.9);
    assert!(applied(&w.review(&better, "2026-10-03T02:00:00Z")).is_some());
    settle(&w.db, t("2026-10-05T09:00:00Z"), 20);
    assert!(matches!(
        w.watch(&better, "2026-10-05T10:00:00Z"),
        Some(Watched::Kept { .. })
    ));
    assert!(w.has_drawn("2026-10-05T10:00:00Z"));
    assert_eq!(w.memory().cards(&e(MAYA)).unwrap().len(), 2);
}

#[test]
fn a_rolled_back_edit_needs_three_new_records_before_it_is_tried_again() {
    let w = world("edit-memo");
    let better = Replay::new(&w.drawn, 0.9);
    assert!(applied(&w.review(&better, "2026-10-03T02:00:00Z")).is_some());
    settle(&w.db, t("2026-10-05T09:00:00Z"), 20);
    assert!(matches!(
        w.watch(&Replay::new(&w.drawn, 0.1), "2026-10-05T10:00:00Z"),
        Some(Watched::RolledBack { .. })
    ));
    let waits = |r: &[Reviewed], has: usize| {
        r.iter().any(|r| {
            matches!(r, Reviewed::Waiting { why, .. }
            if why.contains("needs 3 new records") && why.ends_with(&format!("has {has}")))
        })
    };
    // Memory proposes it again, to the restored card. The replay still favours it, but
    // the evidence is the same.
    let again = w.review(&better, "2026-10-06T02:00:00Z");
    assert!(waits(&again, 0), "{again:?}");
    assert!(!w.has_drawn("2026-10-06T02:00:00Z"));
    // Two new records: still not enough.
    for i in 4..6 {
        w.memory()
            .step(
                &w.drawn,
                &outcome(i, &ForecastId::new(format!("fc-new-{i}"))),
                t("2026-10-06T09:00:00Z"),
            )
            .unwrap();
    }
    let two = w.review(&better, "2026-10-07T02:00:00Z");
    assert!(waits(&two, 2), "{two:?}");
    assert!(!w.has_drawn("2026-10-07T02:00:00Z"));
    // A third: it is tried again, and applied.
    w.memory()
        .step(
            &w.drawn,
            &outcome(6, &ForecastId::new("fc-new-6")),
            t("2026-10-07T09:00:00Z"),
        )
        .unwrap();
    let three = w.review(&better, "2026-10-08T02:00:00Z");
    assert!(applied(&three).is_some(), "{three:?}");
    assert!(w.has_drawn("2026-10-08T02:00:00Z"));
}
