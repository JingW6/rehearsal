//! `[Evidence]` on the real store (done when 1): the properties of `spec/tla/Evidence.tla`,
//! searched by the harness of package 0.3 over a real data folder. Each fails with its
//! first-wording switch on and passes with it off.
//!
//! Record `(t, n)` of the model is record `rec-t-n` in thread `thread-t`, the forecast for
//! question `q` about it is `fc-t-n-q`. Every forecast cites the one belief, a candidate
//! about Maya, and every one settles the way the belief expects, against 0.5.

mod support;

use std::collections::BTreeMap;

use kernel::nouns::BeliefState;
use kernel::nouns::{BeliefId, EventId, ForecastId, Time};
use memory::{FirstWording, Memory, Outcome};
use spec::evidence::{Config, Observation, Property, Question, Record, System, check};
use store::Db;
use support::*;

fn record_id((thread, n): Record) -> String {
    format!("rec-{thread}-{n}")
}

/// Every step happens at one time: the store only asks that time never goes back.
fn now() -> Time {
    t("2026-12-10T12:00:00Z")
}

struct Real {
    db: Db,
    flaws: Vec<FirstWording>,
    belief: BeliefId,
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        let db = folder("evidence-spec");
        let memory = Memory::open(&db).unwrap();
        // Every record of the model, stored in the episode of its thread, so a candidate
        // can point at the first of them.
        for thread in 0..config.threads {
            let lines = (0..config.per_thread)
                .map(|n| {
                    line(
                        &record_id((thread, n)),
                        t("2026-12-01T09:00:00Z").plus(hours(n as i64)),
                        MAYA,
                        "Thanks for telling me early. Send the plan by Monday.",
                    )
                })
                .collect();
            let ep = episode(
                &format!("ep-{thread}"),
                &format!("thread-{thread}"),
                &[MAYA],
                lines,
                0.5,
            );
            memory.store_episode(&ep, now()).unwrap();
        }
        let belief = memory
            .propose(
                &claim(
                    MAYA,
                    "a date is at risk",
                    "asks for the plan in writing the same day",
                ),
                &[EventId::new(record_id((0, 0)))],
                now(),
            )
            .unwrap();
        Real {
            db,
            flaws: flaws.to_vec(),
            belief,
        }
    }

    fn memory(&self) -> Memory<'_> {
        Memory::open(&self.db).unwrap().as_first_worded(&self.flaws)
    }
}

impl System for Real {
    fn settle(&mut self, rec: Record, q: Question) {
        let (thread, n) = rec;
        let id = record_id(rec);
        let outcome = Outcome {
            forecast: ForecastId::new(format!("fc-{thread}-{n}-{q}")),
            row: format!("row-{thread}-{n}-{q}"),
            record: EventId::new(&id),
            thread: format!("thread-{thread}"),
            at: t("2026-12-01T09:00:00Z").plus(hours(n as i64)),
            observed: 1.0,
            stated: 0.5,
            situation: Vec::new(),
        };
        self.memory().step(&self.belief, &outcome, now()).unwrap();
    }

    fn observe(&self) -> Observation {
        let memory = self.memory();
        let view = memory
            .belief(&self.belief)
            .unwrap()
            .expect("the belief is held");
        let mut steps: BTreeMap<Record, u32> = BTreeMap::new();
        for (record, n) in memory.steps_per_record(&self.belief).unwrap() {
            let mut parts = record.as_str().trim_start_matches("rec-").split('-');
            let thread: usize = parts.next().unwrap().parse().unwrap();
            let n_in: usize = parts.next().unwrap().parse().unwrap();
            steps.insert((thread, n_in), n);
        }
        Observation {
            active: view.belief.state == BeliefState::Active,
            steps,
        }
    }
}

#[test]
fn evidence_holds_on_the_real_store() {
    check(&Config::fixed(), Property::ALL, |c| Real::new(c, &[])).unwrap();
}

#[test]
fn counting_outcomes_activates_a_belief_on_two_records() {
    let found = check(
        &Config::written(),
        &[Property::ActiveNeedsThreeRecords],
        |c| Real::new(c, &[FirstWording::CountOutcomes]),
    )
    .expect_err("counting outcomes, not records, lets two records count as three");
    assert_eq!(found.property, "ActiveNeedsThreeRecords");
}

#[test]
fn a_step_per_outcome_moves_a_belief_twice_on_one_record() {
    let found = check(&Config::written(), &[Property::OneStepPerRecord], |c| {
        Real::new(c, &[FirstWording::StepPerOutcome])
    })
    .expect_err("a step per outcome lets one record move the belief twice");
    assert_eq!(found.property, "OneStepPerRecord");
}
