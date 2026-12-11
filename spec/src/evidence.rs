//! `[Evidence]` "Three independent outcomes, from more than one thread, before a belief
//! changes state." One message settles several questions (timing, stance), and every
//! settled forecast cites the belief. From `spec/tla/Evidence.tla` (design §08
//! "Belief"). Package 3.1 implements [`System`].
//!
//! As first worded, outcomes were counted: two records could count as three, and one
//! record could move a belief twice. The fix: evidence is counted per record, never per
//! question, and a belief takes one step per record.

use std::collections::{BTreeMap, BTreeSet};

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Evidence";

pub type Thread = usize;
/// A record: its thread, and its number in the thread.
pub type Record = (Thread, usize);
/// A question a record settles, such as timing or stance.
pub type Question = usize;

/// The model's size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub threads: usize,
    pub per_thread: usize,
    pub questions: usize,
}

impl Config {
    /// `written.activation` and `written.step`: two threads of two records, two questions.
    pub fn written() -> Self {
        Config {
            threads: 2,
            per_thread: 2,
            questions: 2,
        }
    }

    /// `fixed`: the same size.
    pub fn fixed() -> Self {
        Config::written()
    }
}

/// A rule as first worded. Each has its own switch. `Evidence.tla` turns both with one
/// constant, `CountByRecord`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// A belief becomes active on three settled outcomes, not three records.
    CountOutcomes,
    /// A belief takes a step for every settled outcome, not one per record.
    StepPerOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// An active belief rests on three or more records.
    ActiveNeedsThreeRecords,
    /// No record moves the belief more than once.
    OneStepPerRecord,
}

impl Property {
    pub const ALL: &[Property] = &[
        Property::ActiveNeedsThreeRecords,
        Property::OneStepPerRecord,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The forecast for question `q` about record `r` settles.
    Settle(Record, Question),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// The belief is active (else it is still a candidate).
    pub active: bool,
    /// For each record, how many times the belief moved because of it.
    pub steps: BTreeMap<Record, u32>,
}

/// What a real implementation provides so these actions drive it. It holds one belief.
pub trait System {
    /// The forecast for question `q` about record `r` settles. It cites the belief.
    fn settle(&mut self, r: Record, q: Question);
    fn observe(&self) -> Observation;
}

/// Look for a run of `config` that breaks one of `properties`, on a fresh system from
/// `make` for each run.
pub fn check<T: System>(
    config: &Config,
    properties: &[Property],
    make: impl Fn(&Config) -> T,
) -> Result<(), Counterexample> {
    let mut actions = Vec::new();
    for thread in 0..config.threads {
        for n in 0..config.per_thread {
            actions.extend((0..config.questions).map(|q| Action::Settle((thread, n), q)));
        }
    }
    let search = Search {
        spec: SPEC,
        worlds: vec![()],
        actions,
        fair: vec![],
    };
    search.run(properties, |_| Drive::new(make(config)))
}

/// The environment: which forecasts have settled.
struct Drive<T> {
    system: T,
    seen: Observation,
    settled: BTreeSet<(Record, Question)>,
}

impl<T: System> Drive<T> {
    fn new(system: T) -> Self {
        Drive {
            seen: system.observe(),
            system,
            settled: BTreeSet::new(),
        }
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        // A forecast settles once.
        let Action::Settle(r, q) = *action;
        !self.settled.contains(&(r, q))
    }

    fn act(&mut self, action: &Action) -> bool {
        let Action::Settle(r, q) = *action;
        self.settled.insert((r, q));
        self.system.settle(r, q);
        self.seen = self.system.observe();
        true
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        let records: BTreeSet<Record> = self.settled.iter().map(|(r, _)| *r).collect();
        properties.iter().copied().find(|p| match p {
            Property::ActiveNeedsThreeRecords => self.seen.active && records.len() < 3,
            Property::OneStepPerRecord => self.seen.steps.values().any(|&n| n > 1),
        })
    }

    fn unfinished(&self, _: &[Property]) -> Option<Property> {
        None
    }

    fn state(&self) -> String {
        format!("settled {:?}, {:?}", self.settled, self.seen)
    }
}

/// The reference implementation: `Evidence.tla` with one switch per flaw.
#[derive(Clone, Debug)]
pub struct Model {
    count_outcomes: bool,
    step_per_outcome: bool,
    settled: BTreeSet<(Record, Question)>,
    outcomes: u32,
    steps: BTreeMap<Record, u32>,
    active: bool,
}

impl Model {
    pub fn new(_config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            count_outcomes: flaws.contains(&Flaw::CountOutcomes),
            step_per_outcome: flaws.contains(&Flaw::StepPerOutcome),
            settled: BTreeSet::new(),
            outcomes: 0,
            steps: BTreeMap::new(),
            active: false,
        }
    }

    fn enough(&self) -> bool {
        let records: BTreeSet<Record> = self.settled.iter().map(|(r, _)| *r).collect();
        let threads: BTreeSet<Thread> = records.iter().map(|(t, _)| *t).collect();
        let count = if self.count_outcomes {
            self.outcomes as usize
        } else {
            records.len()
        };
        count >= 3 && threads.len() >= 2
    }
}

impl System for Model {
    fn settle(&mut self, r: Record, q: Question) {
        self.settled.insert((r, q));
        self.outcomes += 1;
        let step = self.steps.entry(r).or_insert(0);
        *step = if self.step_per_outcome { *step + 1 } else { 1 };
        if self.enough() {
            self.active = true;
        }
    }

    fn observe(&self) -> Observation {
        Observation {
            active: self.active,
            steps: self.steps.clone(),
        }
    }
}
