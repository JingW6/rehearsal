//! `[Budget]` Concurrent simulation runs share one model budget and one response cache
//! keyed by prompt hash; two workers ask for the same key. From `spec/tla/Budget.tla`
//! (design §08 "Model call"). Package 1.3 implements [`System`].
//!
//! As first worded, two workers could both check the budget and then both spend, and a
//! second response could replace the one a finished run had used. The fix: reserve the
//! budget and call in one step, and the first stored response is the one every run uses.

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Budget";

/// A concurrent caller of the model.
pub type Worker = usize;
/// A response text, named by the worker whose call produced it. Every call returns a
/// different text.
pub type Response = Worker;

/// The model's size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub workers: usize,
    /// Calls the budget pays for.
    pub budget: u32,
}

impl Config {
    /// `written.overspend`: two workers, a budget of one call.
    pub fn written_overspend() -> Self {
        Config {
            workers: 2,
            budget: 1,
        }
    }

    /// `written.replay`: two workers, a budget of two calls.
    pub fn written_replay() -> Self {
        Config {
            workers: 2,
            budget: 2,
        }
    }

    /// `fixed`: three workers, a budget of two calls.
    pub fn fixed() -> Self {
        Config {
            workers: 3,
            budget: 2,
        }
    }
}

/// A rule as first worded. Each has its own switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// Check the budget, then spend, in two steps (`Reserve = FALSE`).
    CheckThenSpend,
    /// Each response that arrives replaces the stored one (`FirstWins = FALSE`).
    LastResponseWins,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    WithinBudget,
    /// Every finished run used the response now stored, so a replay reads what it read.
    ReplayFaithful,
}

impl Property {
    pub const ALL: &[Property] = &[Property::WithinBudget, Property::ReplayFaithful];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Worker `w` takes its next step.
    Step(Worker),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// Calls paid for.
    pub spent: u32,
    /// The response stored under the key.
    pub cached: Option<Response>,
    /// For each worker whose run has finished, the response it used.
    pub used: Vec<Option<Response>>,
}

/// What a real implementation provides so these actions drive it. Every worker asks for
/// the same prompt.
pub trait System {
    /// Worker `w` takes its next step of one model call: use the stored response, reserve
    /// the budget, call, store the response, or be refused for want of budget.
    fn step(&mut self, w: Worker);
    fn observe(&self) -> Observation;
}

/// Look for a run of `config` that breaks one of `properties`, on a fresh system from
/// `make` for each run.
pub fn check<T: System>(
    config: &Config,
    properties: &[Property],
    make: impl Fn(&Config) -> T,
) -> Result<(), Counterexample> {
    let search = Search {
        spec: SPEC,
        worlds: vec![()],
        actions: (0..config.workers).map(Action::Step).collect(),
        fair: vec![],
    };
    search.run(properties, |_| Drive::new(config.budget, make(config)))
}

struct Drive<T> {
    system: T,
    seen: Observation,
    budget: u32,
}

impl<T: System> Drive<T> {
    fn new(budget: u32, system: T) -> Self {
        Drive {
            seen: system.observe(),
            system,
            budget,
        }
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, _: &Action) -> bool {
        true
    }

    fn act(&mut self, action: &Action) -> bool {
        let before = self.seen.clone();
        let Action::Step(w) = *action;
        self.system.step(w);
        self.seen = self.system.observe();
        before != self.seen
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        let seen = &self.seen;
        properties.iter().copied().find(|p| match p {
            Property::WithinBudget => seen.spent > self.budget,
            Property::ReplayFaithful => seen
                .used
                .iter()
                .any(|used| used.is_some() && *used != seen.cached),
        })
    }

    fn unfinished(&self, _: &[Property]) -> Option<Property> {
        None
    }

    fn state(&self) -> String {
        format!("{:?}", self.seen)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pc {
    Start,
    Checked,
    Called,
    Done,
    Refused,
}

/// The reference implementation: `Budget.tla` with one switch per flaw.
#[derive(Clone, Debug)]
pub struct Model {
    reserve: bool,
    first_wins: bool,
    budget: u32,
    pc: Vec<Pc>,
    spent: u32,
    cache: Option<Response>,
    used: Vec<Option<Response>>,
}

impl Model {
    pub fn new(config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            reserve: !flaws.contains(&Flaw::CheckThenSpend),
            first_wins: !flaws.contains(&Flaw::LastResponseWins),
            budget: config.budget,
            pc: vec![Pc::Start; config.workers],
            spent: 0,
            cache: None,
            used: vec![None; config.workers],
        }
    }
}

impl System for Model {
    fn step(&mut self, w: Worker) {
        self.pc[w] = match self.pc[w] {
            // Hit
            Pc::Start if self.cache.is_some() => {
                self.used[w] = self.cache;
                Pc::Done
            }
            // Refuse
            Pc::Start if self.spent >= self.budget => Pc::Refused,
            // Take: check and spend in one step
            Pc::Start if self.reserve => {
                self.spent += 1;
                Pc::Called
            }
            // Check
            Pc::Start => Pc::Checked,
            // Pay
            Pc::Checked => {
                self.spent += 1;
                Pc::Called
            }
            // Store
            Pc::Called => {
                if self.first_wins && self.cache.is_some() {
                    self.used[w] = self.cache;
                } else {
                    self.cache = Some(w);
                    self.used[w] = Some(w);
                }
                Pc::Done
            }
            pc @ (Pc::Done | Pc::Refused) => pc,
        };
    }

    fn observe(&self) -> Observation {
        Observation {
            spent: self.spent,
            cached: self.cache,
            used: self.used.clone(),
        }
    }
}
