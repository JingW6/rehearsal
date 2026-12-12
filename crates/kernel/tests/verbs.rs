//! The seven verbs over a real (in-memory) store: sentences 4, 7 and 8 of the issue.

mod support;

use std::collections::BTreeMap;

use kernel::api::{
    BaselinesFor, Cursor, Cut, LogId, ObserverFor, Page, Row, Source, SourceError, Store, ask,
    commit, observe, predicate_observers, revise, settle,
};
use kernel::engine::{Frame, run_set};
use kernel::ledger::{Forecast, Origin, Resolved, Rule, SetupKey};
use kernel::nouns::{
    Belief, BeliefId, BeliefState, EntityId, Event, EventId, SourceId, Time, Value,
};
use kernel::questions::{Distribution, Question, Reading, VoidReason};
use kernel::schema::{Grounding, Pack};
use support::{MemStore, t, toy, toy_forms};

struct OnePage(Page);

impl Source for OnePage {
    fn read(&self, _from: &Cursor) -> Result<Page, SourceError> {
        Ok(self.0.clone())
    }
}

fn cursor(source: &str, position: &str, watermark: Time) -> Cursor {
    Cursor {
        source: SourceId::new(source),
        position: position.into(),
        watermark,
    }
}

fn filled(id: &str, at: Time) -> Event {
    let mut fields = BTreeMap::new();
    fields.insert("litres".to_owned(), Value::Number(20.0));
    let mut e = Event::draft("_toy/filled", at, vec![EntityId::new("pump-1")], fields);
    e.id = EventId::new(id);
    e.content_key = Some(format!("key-{id}"));
    e
}

fn question(
    pack: &Pack,
    template: &str,
    subject: &str,
    opened: Time,
    carriers: &[&str],
) -> Question {
    pack.schema.questions[&template.into()].fill(
        EntityId::new(subject),
        opened,
        carriers.iter().map(|c| SourceId::new(*c)).collect(),
    )
}

fn frame(pack: &Pack, q: &Question, as_of: Time) -> Frame {
    Frame {
        as_of,
        recorded_at: as_of,
        horizon: q.due,
        seed: 7,
        setup: SetupKey::for_template(&pack.schema, &q.template, &[], None, None).unwrap(),
    }
}

fn yes_no(yes: f64) -> Distribution {
    Distribution::Outcomes(BTreeMap::from([
        ("yes".into(), yes),
        ("no".into(), 1.0 - yes),
    ]))
}

fn ledger(store: &MemStore) -> Vec<Row> {
    store
        .read(
            LogId::Ledger,
            &Cut {
                recorded_at: Time::LATEST,
            },
        )
        .unwrap()
        .rows
}

fn half() -> Box<BaselinesFor<'static>> {
    Box::new(|_: &Forecast| vec![("half".to_owned(), yes_no(0.5))])
}

#[test]
fn observe_appends_a_page_with_its_cursor_and_links_a_record_already_held() {
    let store = MemStore::new();
    let now = t("2026-03-05T10:00:00Z");
    let page = Page {
        events: vec![
            filled("a", t("2026-03-05T08:00:00Z")),
            filled("b", t("2026-03-05T09:00:00Z")),
        ],
        next: cursor("files", "2", t("2026-03-05T09:30:00Z")),
    };
    let source = OnePage(page);
    let first = observe(&store, &source, &cursor("files", "0", Time::EARLIEST), now).unwrap();
    assert_eq!((first.added, first.linked), (2, 0));
    let again = observe(&store, &source, &first.cursor, now).unwrap();
    assert_eq!((again.added, again.linked), (0, 2));

    let rows = store
        .read(LogId::Observed, &Cut { recorded_at: now })
        .unwrap();
    assert_eq!(rows.rows.len(), 2);
    assert!(rows.rows.iter().all(|r| r.recorded_at() == now));
    assert_eq!(
        rows.watermarks[&SourceId::new("files")],
        t("2026-03-05T09:30:00Z")
    );
}

#[test]
fn ask_returns_a_distribution_in_the_question_s_answer_shape() {
    let (pack, fixtures) = toy();
    let run = fixtures.run.as_ref().unwrap();
    let history = fixtures.history(&run.frame);
    let runs = run_set(
        &fixtures.world,
        &toy_forms(),
        &history,
        &run.frame,
        &run.choice,
        40,
        4,
    )
    .unwrap();
    let logs: Vec<_> = runs.iter().map(|r| r.log(&history, &run.frame)).collect();
    let observers = predicate_observers();

    let q = question(&pack, "_toy/filled_by-v1", "pump-1", run.frame.as_of, &[]);
    let asked = ask(&q, &*observers, &logs).unwrap();
    assert_eq!(asked.values, 40);
    let Some(Distribution::Outcomes(p)) = asked.distribution else {
        panic!("named outcomes")
    };
    assert!((p["yes"] + p["no"] - 1.0).abs() < 1e-9);
    assert!(p["yes"] > 0.0 && p["no"] > 0.0, "{p:?}");

    let q = question(&pack, "_toy/level_at-v1", "tank-a", run.frame.as_of, &[]);
    let asked = ask(&q, &*observers, &logs).unwrap();
    let Some(Distribution::Quantiles { unit, points }) = asked.distribution else {
        panic!("a number")
    };
    assert_eq!(unit, "litres");
    assert!(
        points
            .windows(2)
            .all(|w| w[0].level < w[1].level && w[0].value <= w[1].value)
    );
    assert!(
        points.iter().all(|q| (66.0..=100.0).contains(&q.value)),
        "{points:?}"
    );
    assert!(points.first().unwrap().value < points.last().unwrap().value);
}

#[test]
fn commit_refuses_a_forecast_written_after_its_answer() {
    let (pack, fixtures) = toy();
    let store = MemStore::with_events(&fixtures.events);
    let opened = t("2026-03-02T09:00:00Z");
    let q = question(&pack, "_toy/filled_by-v1", "pump-1", opened, &[]);
    let observers = predicate_observers();

    // At the stimulus: accepted.
    let on_time = Forecast::new(
        q.clone(),
        frame(&pack, &q, opened),
        yes_no(0.7),
        Origin::Shadow,
        opened,
    );
    commit(&store, &on_time, &*observers).unwrap();

    // After the pump ran and the app learned it: the answer exists, so no live forecast.
    let late_at = t("2026-03-02T13:00:00Z");
    let late = Forecast::new(
        q.clone(),
        frame(&pack, &q, opened),
        yes_no(0.9),
        Origin::Shadow,
        late_at,
    );
    let err = commit(&store, &late, &*observers).unwrap_err().to_string();
    assert!(err.contains("answer"), "{err}");

    // A backtest may be written late, because its frame stops at the stimulus.
    let backtest = Forecast::new(
        q.clone(),
        frame(&pack, &q, opened),
        yes_no(0.6),
        Origin::Backtest,
        late_at,
    );
    commit(&store, &backtest, &*observers).unwrap();

    // No forecast may see past its stimulus.
    let peeking = Forecast::new(
        q.clone(),
        frame(&pack, &q, late_at),
        yes_no(0.6),
        Origin::Backtest,
        late_at,
    );
    assert!(commit(&store, &peeking, &*observers).is_err());

    // The distribution must be in the question's answer shape.
    let bad = Forecast::new(
        q.clone(),
        frame(&pack, &q, opened),
        yes_no(1.3),
        Origin::Shadow,
        late_at,
    );
    assert!(commit(&store, &bad, &*observers).is_err());
    let number = Forecast::new(
        q.clone(),
        frame(&pack, &q, opened),
        Distribution::Quantiles {
            unit: "litres".into(),
            points: vec![],
        },
        Origin::Shadow,
        late_at,
    );
    assert!(commit(&store, &number, &*observers).is_err());

    // A question nothing can settle cannot be forecast.
    let none: Box<ObserverFor<'static>> = Box::new(|_: &Question| None);
    let unsettleable = Forecast::new(
        q.clone(),
        frame(&pack, &q, opened),
        yes_no(0.5),
        Origin::Shadow,
        late_at,
    );
    assert!(commit(&store, &unsettleable, &*none).is_err());

    assert_eq!(store.count(LogId::Ledger), 2);
}

#[test]
fn settle_reads_the_answer_then_scores_it_against_the_baselines() {
    let (pack, fixtures) = toy();
    let store = MemStore::with_events(&fixtures.events);
    let opened = t("2026-03-02T09:00:00Z");
    let q = question(&pack, "_toy/filled_by-v1", "pump-1", opened, &[]);
    let f = Forecast::new(
        q.clone(),
        frame(&pack, &q, opened),
        yes_no(0.7),
        Origin::Shadow,
        opened,
    );
    let observers = predicate_observers();
    commit(&store, &f, &*observers).unwrap();

    let early = settle(&store, t("2026-03-02T11:00:00Z"), &*observers, &*half()).unwrap();
    assert_eq!((early.resolved, early.open), (0, 1));

    let done = settle(&store, t("2026-03-02T13:00:00Z"), &*observers, &*half()).unwrap();
    assert_eq!((done.resolved, done.scored), (1, 1));
    let again = settle(&store, t("2026-03-02T14:00:00Z"), &*observers, &*half()).unwrap();
    assert_eq!((again.resolved, again.corrected, again.scored), (0, 0, 0));

    let rows = ledger(&store);
    let resolution = rows
        .iter()
        .find_map(|r| match r {
            Row::Resolution(x) => Some(x),
            _ => None,
        })
        .unwrap();
    assert_eq!(resolution.found, Resolved::Value(Value::Text("yes".into())));
    assert_eq!(resolution.cites, vec![EventId::new("ev-04")]);
    let score = rows
        .iter()
        .find_map(|r| match r {
            Row::Score(x) => Some(x),
            _ => None,
        })
        .unwrap();
    assert_eq!(score.rule, Rule::Brier);
    // 70% that came true: (0.7 − 1)². The even baseline: 0.5².
    assert!(
        (score.value.as_number().unwrap() - 0.09).abs() < 1e-12,
        "{}",
        score.value
    );
    assert!((score.baselines["half"].as_number().unwrap() - 0.25).abs() < 1e-12);
    assert_eq!(score.setup, f.frame.setup.digest());
}

#[test]
fn silence_settles_only_past_the_watermark_and_late_evidence_adds_a_correction() {
    let (pack, _) = toy();
    let store = MemStore::new();
    let opened = t("2026-03-01T09:00:00Z");
    let q = question(&pack, "_toy/filled_by-v1", "pump-1", opened, &["files"]);
    let f = Forecast::new(
        q.clone(),
        frame(&pack, &q, opened),
        yes_no(0.3),
        Origin::Shadow,
        opened,
    );
    let observers = predicate_observers();
    commit(&store, &f, &*observers).unwrap();

    // The source has been read only to 12:00; the window closes at 15:00.
    let empty = |position: &str, watermark: Time| {
        OnePage(Page {
            events: vec![],
            next: cursor("files", position, watermark),
        })
    };
    observe(
        &store,
        &empty("1", t("2026-03-01T12:00:00Z")),
        &cursor("files", "0", Time::EARLIEST),
        t("2026-03-01T12:00:00Z"),
    )
    .unwrap();
    let s = settle(&store, t("2026-03-01T17:00:00Z"), &*observers, &*half()).unwrap();
    assert_eq!(
        (s.resolved, s.open),
        (0, 1),
        "silence settled before the source was read past the due time"
    );

    // Simulated and proposed events are never evidence.
    let ghost = filled("ghost", t("2026-03-01T11:00:00Z"));
    let mut sim = ghost.clone();
    sim.recorded_at = t("2026-03-01T17:30:00Z");
    store
        .append(
            LogId::Simulated,
            sim.recorded_at,
            &[Row::Event(sim.clone())],
            None,
        )
        .unwrap();
    store
        .append(LogId::Proposed, sim.recorded_at, &[Row::Event(sim)], None)
        .unwrap();

    observe(
        &store,
        &empty("2", t("2026-03-01T18:00:00Z")),
        &cursor("files", "1", Time::EARLIEST),
        t("2026-03-01T18:00:00Z"),
    )
    .unwrap();
    let s = settle(&store, t("2026-03-01T18:00:00Z"), &*observers, &*half()).unwrap();
    assert_eq!(s.resolved, 1);
    let first = ledger(&store)
        .into_iter()
        .find_map(|r| match r {
            Row::Resolution(x) => Some(x),
            _ => None,
        })
        .unwrap();
    assert_eq!(first.found, Resolved::Value(Value::Text("no".into())));

    // A source connected later holds a run inside the window.
    let late = OnePage(Page {
        events: vec![filled("late", t("2026-03-01T11:00:00Z"))],
        next: cursor("archive", "1", t("2026-03-05T00:00:00Z")),
    });
    observe(
        &store,
        &late,
        &cursor("archive", "0", Time::EARLIEST),
        t("2026-03-05T10:00:00Z"),
    )
    .unwrap();
    let s = settle(&store, t("2026-03-05T11:00:00Z"), &*observers, &*half()).unwrap();
    assert_eq!((s.resolved, s.corrected, s.scored), (0, 1, 1));

    let rows = ledger(&store);
    let correction = rows
        .iter()
        .find_map(|r| match r {
            Row::Correction(x) => Some(x),
            _ => None,
        })
        .unwrap();
    assert_eq!(correction.replaces, first.id);
    assert_eq!(correction.found, Resolved::Value(Value::Text("yes".into())));
    // The first row stays.
    assert!(
        rows.iter()
            .any(|r| matches!(r, Row::Resolution(x) if x.id == first.id))
    );
    assert_eq!(
        rows.iter().filter(|r| matches!(r, Row::Score(_))).count(),
        2
    );
}

#[test]
fn a_forecast_that_cannot_be_read_goes_void_after_the_grace() {
    let (pack, _) = toy();
    let store = MemStore::new();
    let opened = t("2026-03-01T09:00:00Z");
    let q = question(&pack, "_toy/filled_by-v1", "pump-1", opened, &["files"]);
    let f = Forecast::new(
        q.clone(),
        frame(&pack, &q, opened),
        yes_no(0.3),
        Origin::Shadow,
        opened,
    );
    let observers = predicate_observers();
    commit(&store, &f, &*observers).unwrap();

    let within = settle(&store, t("2026-03-07T09:00:00Z"), &*observers, &*half()).unwrap();
    assert_eq!(within.open, 1);
    let after = settle(&store, t("2026-03-09T09:00:00Z"), &*observers, &*half()).unwrap();
    assert_eq!((after.voided, after.scored), (1, 0));
    let r = ledger(&store)
        .into_iter()
        .find_map(|r| match r {
            Row::Resolution(x) => Some(x),
            _ => None,
        })
        .unwrap();
    assert_eq!(r.found, Resolved::Void(VoidReason::NotObservable));
}

#[test]
fn the_three_observer_results() {
    let (pack, fixtures) = toy();
    let q = question(
        &pack,
        "_toy/filled_by-v1",
        "pump-1",
        t("2026-03-02T09:00:00Z"),
        &[],
    );
    let observer = q
        .predicate_observer()
        .expect("the toy question settles by rule");
    let log = |now: &str| fixtures.log(t(now), t(now));
    use kernel::api::Observer;
    assert!(matches!(
        observer.read(&log("2026-03-02T11:00:00Z")),
        Reading::NotYet
    ));
    assert!(matches!(
        observer.read(&log("2026-03-02T13:00:00Z")),
        Reading::Value { .. }
    ));
    let broken = question(
        &pack,
        "_toy/filled_by-v1",
        "pump-1",
        t("2026-03-03T09:00:00Z"),
        &[],
    );
    assert!(matches!(
        broken
            .predicate_observer()
            .unwrap()
            .read(&log("2026-03-03T16:00:00Z")),
        Reading::Void(VoidReason::Condition(_))
    ));
}

fn belief(version: u32, estimate: f64, confidence: f64, evidence: &[&str]) -> Belief {
    Belief {
        id: BeliefId::new("b-start"),
        version,
        about: EntityId::new("pump-1"),
        of: "_toy/pump_fill-v1:p_start".into(),
        estimate: Value::Number(estimate),
        spread: Some(0.1),
        confidence,
        grounding: Grounding::Assumed,
        state: BeliefState::Active,
        evidence: evidence.iter().map(|e| EventId::new(*e)).collect(),
        valid_from: t("2026-01-01T00:00:00Z"),
        valid_until: None,
        recorded_at: Time::EARLIEST,
        rolls_back: None,
    }
}

#[test]
fn revise_takes_one_bounded_step_per_new_record_behind_the_gate_with_a_way_back() {
    use kernel::api::Revision::{RollBack, Step};
    let store = MemStore::new();
    let pass = |_: &kernel::api::Revision| true;
    let fail = |_: &kernel::api::Revision| false;
    let now = t("2026-03-10T00:00:00Z");
    let applied = |r: kernel::api::Revised| r.applied.len();

    assert_eq!(
        applied(revise(&store, now, &[Step(belief(1, 0.8, 0.6, &[]))], &pass).unwrap()),
        1
    );
    assert_eq!(
        applied(revise(&store, now, &[Step(belief(2, 0.8, 0.7, &["ev-04"]))], &pass).unwrap()),
        1
    );

    let refused = |r: kernel::api::Revised| {
        r.refused
            .into_iter()
            .map(|(_, why)| why)
            .collect::<Vec<_>>()
            .join("; ")
    };
    // Too big a step for one record.
    let why = refused(
        revise(
            &store,
            now,
            &[Step(belief(3, 0.8, 0.95, &["ev-05"]))],
            &pass,
        )
        .unwrap(),
    );
    assert!(why.contains("step"), "{why}");
    // The same record twice.
    let why = refused(
        revise(
            &store,
            now,
            &[Step(belief(3, 0.8, 0.75, &["ev-04"]))],
            &pass,
        )
        .unwrap(),
    );
    assert!(why.contains("ev-04"), "{why}");
    // The gate says no.
    let why = refused(
        revise(
            &store,
            now,
            &[Step(belief(3, 0.8, 0.75, &["ev-05"]))],
            &fail,
        )
        .unwrap(),
    );
    assert!(why.contains("gate"), "{why}");
    // A stale version.
    let why = refused(
        revise(
            &store,
            now,
            &[Step(belief(2, 0.8, 0.75, &["ev-05"]))],
            &pass,
        )
        .unwrap(),
    );
    assert!(why.contains("version"), "{why}");

    // The way back, and a rolled-back change needs new evidence.
    assert_eq!(
        applied(
            revise(
                &store,
                now,
                &[RollBack {
                    belief: BeliefId::new("b-start"),
                    to: 1
                }],
                &fail
            )
            .unwrap()
        ),
        1
    );
    let why =
        refused(revise(&store, now, &[Step(belief(4, 0.8, 0.7, &["ev-04"]))], &pass).unwrap());
    assert!(why.contains("ev-04"), "{why}");
    assert_eq!(
        applied(
            revise(
                &store,
                now,
                &[Step(belief(4, 0.8, 0.68, &["ev-05"]))],
                &pass
            )
            .unwrap()
        ),
        1
    );

    let versions: Vec<Belief> = store
        .read(LogId::Beliefs, &Cut { recorded_at: now })
        .unwrap()
        .rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Belief(b) => Some(b),
            _ => None,
        })
        .collect();
    assert_eq!(
        versions.iter().map(|b| b.version).collect::<Vec<_>>(),
        vec![1, 2, 3, 4]
    );
    assert_eq!(versions[2].rolls_back, Some(2));
    assert_eq!(versions[2].confidence, 0.6);
    assert!(versions.iter().all(|b| b.recorded_at == now));
}
