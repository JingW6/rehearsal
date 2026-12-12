//! `[Revise]` on the real store (done when 1): no edit is applied twice on the same
//! evidence, and no promotion happens inside the dwell. The properties of
//! `spec/tla/Revise.tla`, searched by the harness of package 0.3 over a real data folder
//! with memory and learn. Each fails with its first-wording switch on and passes with it
//! off.
//!
//! The card edit is one row: a belief about Maya, active from three records, which memory
//! proposes to add to her card. "New evidence" is three more records stepping that
//! belief. Whether the replay favours the card with the row is the test's to say: the
//! edit "passes" with a replay that favours it, and "loses" with one that does not. The
//! behaviour class is one variable of Maya's with an assumed, a fitted and a voice
//! behaviour; "beats" and "falls" write the scores that earn a promotion or a demotion.
//!
//! One week of the model is 14 days here, so its dwell of 2 weeks is learn's 28 days.
//! Every other step takes a minute, and the window is 30 seconds, so a class is judged on
//! the scores its step wrote.

mod support;

use std::cell::Cell;

use kernel::ledger::{BehaviourKey, Forecast};
use kernel::nouns::{BeliefId, EventId, ForecastId, KindId, Span, Time};
use kernel::questions::Distribution;
use kernel::schema::{Grounding, Schema};
use learn::{CardReplay, Class, FirstWording, Learn, Rules};
use memory::{CardRow, Memory, Outcome};
use scoring::ledger::PAST_FREQUENCY;
use spec::revise::{Config, Observation, Property, System, check};
use store::Db;
use support::*;

const ASSUMED: &str = "people/reply-assumed";
const FITTED: &str = "people/reply-fitted";
const VOICE: &str = "people/reply-voice";
const VAR: &str = "replies";

/// Records `rec-0` to `rec-8`: three make the belief active, and each piece of new
/// evidence is three more.
const RECORDS: usize = 9;

fn record(i: usize) -> String {
    format!("rec-{i}")
}

fn the_schema() -> Schema {
    schema(vec![
        behaviour(ASSUMED, variable(VAR), Grounding::Assumed, "assumed_rate"),
        behaviour(FITTED, variable(VAR), Grounding::Fitted, "base_rate"),
        behaviour(VOICE, variable(VAR), Grounding::Voice, "persona"),
    ])
}

fn class_key(c: Class) -> BehaviourKey {
    match c {
        Class::Assumed => key(ASSUMED, Grounding::Assumed, "assumed_rate"),
        Class::Fitted => key(FITTED, Grounding::Fitted, "base_rate"),
        Class::Voice => key(VOICE, Grounding::Voice, "persona"),
    }
}

/// A card with the belief's row does better when `favour` is on, worse when it is off;
/// a card without it always gives an even chance. Every test forecast settles "yes".
struct Replay<'a> {
    belief: &'a BeliefId,
    favour: bool,
}

impl CardReplay for Replay<'_> {
    fn replay(&self, rows: &[CardRow], _: &Forecast) -> Result<Distribution, String> {
        let has = rows.iter().any(|r| r.belief == *self.belief);
        Ok(yes_no(match (has, self.favour) {
            (false, _) => 0.5,
            (true, true) => 1.0,
            (true, false) => 0.0,
        }))
    }
}

struct Real {
    db: Db,
    flaws: Vec<FirstWording>,
    schema: Schema,
    belief: BeliefId,
    now: Cell<Time>,
    evidence: usize,
}

impl Real {
    fn new(flaws: &[FirstWording]) -> Real {
        // A thousand runs of up to 32 steps each, on a scratch folder that skips the
        // disk flush.
        let db = fast_folder("revise-spec");
        let start = t("2026-10-01T09:00:00Z");
        let memory = Memory::open(&db).unwrap();
        for i in 0..RECORDS {
            let at = start.plus(hours(i as i64));
            memory
                .store_episode(
                    &note(
                        &record(i),
                        &format!("thread-{i}"),
                        MAYA,
                        at,
                        "Thanks for the warning. Send me the plan in writing today.",
                    ),
                    at,
                )
                .unwrap();
        }
        let belief = memory
            .propose(
                &claim(
                    MAYA,
                    "a date is at risk",
                    "asks for the plan in writing the same day",
                ),
                &[EventId::new(record(0))],
                t("2026-10-02T09:00:00Z"),
            )
            .unwrap();
        let real = Real {
            db,
            flaws: flaws.to_vec(),
            schema: the_schema(),
            belief,
            now: Cell::new(t("2026-10-03T09:00:00Z")),
            evidence: 0,
        };
        real.step_belief(0..3);
        // Four settled forecasts about Maya, so the gate has a held-out share to replay.
        let now = real.tick();
        let rows = (0..4)
            .flat_map(|i| {
                let f = forecast(
                    REPLY,
                    MAYA,
                    now.plus(Span(-(i + 1))),
                    now,
                    yes_no(0.5),
                    vec![],
                );
                settled(&f, yes(), now, &[])
            })
            .collect();
        append(&real.db, now, rows);
        real
    }

    fn tick(&self) -> Time {
        let next = self.now.get().plus(Span(60));
        self.now.set(next);
        next
    }

    fn learn(&self) -> Learn<'_> {
        let rules = Rules {
            promote_after: 4,
            resamples: 200,
            window_forecasts: 1,
            window_span: Span(30),
            watch: 2,
            ..Rules::default()
        };
        Learn::with_rules(&self.db, rules)
            .unwrap()
            .as_first_worded(&self.flaws)
    }

    /// Records `range` step the belief, each as expected, so its confidence holds.
    fn step_belief(&self, range: std::ops::Range<usize>) {
        let memory = Memory::open(&self.db).unwrap();
        for i in range {
            let now = self.tick();
            let outcome = Outcome {
                forecast: ForecastId::new(format!("fc-{}", record(i))),
                row: format!("row-{}", record(i)),
                record: EventId::new(record(i)),
                thread: format!("thread-{i}"),
                at: t("2026-10-01T09:00:00Z").plus(hours(i as i64)),
                observed: 0.5,
                stated: 0.5,
                situation: Vec::new(),
            };
            memory.step(&self.belief, &outcome, now).unwrap();
        }
    }

    fn class(&self) -> Class {
        self.learn()
            .standing(
                &self.schema,
                &e(MAYA),
                &KindId::new(PERSON),
                &variable(VAR),
                self.now.get(),
            )
            .unwrap()
            .expect("the variable has rungs")
            .class
    }

    /// Four questions, each forecast under the classes given with the scores given, and
    /// the fitted class's past-frequency baseline; then the ladder is evaluated.
    fn scores(&mut self, under: &[(Class, f64)], past: f64) {
        let now = self.tick();
        let mut rows = Vec::new();
        for q in 0..4 {
            let opened = now.plus(Span(-(q + 1)));
            for (class, value) in under {
                let f = forecast(
                    REPLY,
                    MAYA,
                    opened,
                    now,
                    yes_no(0.5),
                    vec![class_key(*class)],
                );
                rows.extend(scored(&f, yes(), now, *value, &[(PAST_FREQUENCY, past)]));
            }
        }
        append(&self.db, now, rows);
        self.learn()
            .evaluate_all(&self.schema, &ledger(&self.db, now), now)
            .unwrap();
    }
}

impl System for Real {
    fn new_evidence(&mut self) {
        let from = 3 + 3 * self.evidence;
        self.evidence += 1;
        self.step_belief(from..from + 3);
    }

    fn next_week(&mut self) {
        self.now.set(self.now.get().plus(days(14)));
    }

    fn edit_passes(&mut self) {
        let now = self.tick();
        Memory::open(&self.db).unwrap().consolidate(now).unwrap();
        let replay = Replay {
            belief: &self.belief,
            favour: true,
        };
        self.learn()
            .review(&ledger(&self.db, now), &e(MAYA), &replay, now)
            .unwrap();
    }

    fn edit_loses(&mut self) {
        // Two forecasts about Maya settle after the edit, and the edited card does worse
        // on them.
        let now = self.tick();
        let rows = (0..2)
            .flat_map(|i| {
                let f = forecast(
                    REPLY,
                    MAYA,
                    now.plus(Span(-(i + 1))),
                    now,
                    yes_no(0.5),
                    vec![],
                );
                settled(&f, yes(), now, &[])
            })
            .collect();
        append(&self.db, now, rows);
        let replay = Replay {
            belief: &self.belief,
            favour: false,
        };
        self.learn()
            .watch(&ledger(&self.db, now), &e(MAYA), &replay, now)
            .unwrap();
    }

    fn class_beats(&mut self) {
        // The class above scores 0.1 where the class in force scores 0.5, which holds
        // even with the fitted class's past frequency.
        match self.class() {
            Class::Assumed => self.scores(&[(Class::Assumed, 0.5), (Class::Fitted, 0.1)], 0.5),
            Class::Fitted => self.scores(&[(Class::Fitted, 0.5), (Class::Voice, 0.1)], 0.5),
            Class::Voice => {}
        }
    }

    fn class_falls(&mut self) {
        match self.class() {
            Class::Assumed => {}
            // Fitted falls below the entity's own past frequency.
            Class::Fitted => self.scores(&[(Class::Fitted, 0.5)], 0.1),
            // A voice falls below the fitted class on the same questions.
            Class::Voice => self.scores(&[(Class::Voice, 0.5), (Class::Fitted, 0.1)], 0.1),
        }
    }

    fn observe(&self) -> Observation {
        let card = Memory::open(&self.db)
            .unwrap()
            .card(&e(MAYA), self.now.get())
            .unwrap();
        Observation {
            applied: card.is_some_and(|c| c.rows.iter().any(|r| r.belief == self.belief)),
            class: self.class() as u8,
        }
    }
}

#[test]
fn revise_holds_on_the_real_store() {
    check(&Config::fixed(), Property::ALL, |_| Real::new(&[])).unwrap();
}

#[test]
fn without_the_memo_a_rolled_back_edit_is_applied_again_on_the_same_evidence() {
    let found = check(
        &Config::written(),
        &[Property::AppliedOncePerEvidence],
        |_| Real::new(&[FirstWording::NoMemo]),
    )
    .expect_err("with no memo, a rolled-back edit comes straight back");
    assert_eq!(found.property, "AppliedOncePerEvidence");
}

#[test]
fn without_the_dwell_a_class_is_promoted_straight_after_a_demotion() {
    let found = check(&Config::written(), &[Property::NoFlap], |_| {
        Real::new(&[FirstWording::NoDwell])
    })
    .expect_err("with no dwell, a demoted class is promoted again at once");
    assert_eq!(found.property, "NoFlap");
}

/// The adapter drives what it says it does: the edit is applied, rolled back, held back
/// on the same evidence, and applied again after new evidence; the class climbs, falls,
/// waits out the dwell, and climbs again.
#[test]
fn the_adapter_moves_the_real_edit_and_class() {
    let mut real = Real::new(&[]);
    let seen = |r: &Real| r.observe();
    assert_eq!(
        seen(&real),
        Observation {
            applied: false,
            class: 1
        }
    );
    real.edit_passes();
    assert!(seen(&real).applied, "the gate applies the edit");
    real.edit_loses();
    assert!(!seen(&real).applied, "the watch rolls it back");
    real.edit_passes();
    assert!(!seen(&real).applied, "not again on the same evidence");
    real.new_evidence();
    real.edit_passes();
    assert!(seen(&real).applied, "again after three new records");

    real.class_beats();
    assert_eq!(seen(&real).class, 2);
    real.class_beats();
    assert_eq!(seen(&real).class, 3);
    real.class_falls();
    assert_eq!(seen(&real).class, 2);
    real.class_beats();
    assert_eq!(seen(&real).class, 2, "inside the dwell");
    real.next_week();
    real.next_week();
    real.class_beats();
    assert_eq!(seen(&real).class, 3, "after the dwell");
}
