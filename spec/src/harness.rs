//! The search every specification shares: random runs of its actions, every property
//! checked after every step, and a failing run cut down to a short trace.
//!
//! The harness plays the environment. At each step it draws one of the actions the
//! environment allows at that moment (no reply before the message was sent, no tick past
//! the model's horizon), so no step is wasted. An action the system refuses is the
//! system's own business: it is passed in, and the system leaves its state alone.
//!
//! Properties come in three sorts. An invariant must hold in every state. A step property
//! (Erase's `RowsStay`, `ScoresStay`) must hold across every step. An "eventually"
//! property must hold once the actions that fairness guarantees (the specification's `WF`
//! and `SF` clauses) have run until nothing changes; that run comes after the random one,
//! and its states are checked too.
//!
//! A failing run is first shrunk by proptest, then cut further by deleting runs of steps
//! for as long as the same property still breaks. The search is seeded, so a check finds
//! the same trace every time.

use std::fmt::{self, Debug};
use std::panic::{self, AssertUnwindSafe};

use proptest::collection::vec;
use proptest::prelude::any;
use proptest::sample::{Index, select};
use proptest::test_runner::{Config, RngAlgorithm, TestCaseError, TestError, TestRng, TestRunner};

/// Runs tried per check.
pub const CASES: u32 = 1_000;
/// Steps per run, at most. Every trace TLC printed has 8 steps or fewer.
pub const LONGEST: usize = 32;
/// Rounds of fair actions, at most, before the "eventually" properties are read.
const FAIR_ROUNDS: usize = 64;

/// A run that breaks a property: the property, the world it ran in, the steps and the
/// state it ended in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counterexample {
    pub spec: &'static str,
    /// The property's name, as in the specification.
    pub property: String,
    /// The world the run started in, for a specification with more than one.
    pub world: Option<String>,
    pub trace: Vec<String>,
    pub state: String,
}

impl fmt::Display for Counterexample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}: {} is broken", self.spec, self.property)?;
        if let Some(world) = &self.world {
            writeln!(f, "  world: {world}")?;
        }
        for (i, step) in self.trace.iter().enumerate() {
            writeln!(f, "  {:>2}. {step}", i + 1)?;
        }
        write!(f, "  state: {}", self.state)
    }
}

impl std::error::Error for Counterexample {}

/// One specification's environment wrapped round a system under test.
pub(crate) trait Driver {
    type Action: Clone + Debug + 'static;
    type Property: Copy + Debug + PartialEq + 'static;

    /// The environment allows `action` now.
    fn allows(&self, action: &Self::Action) -> bool;
    /// Do `action`, which the environment allows. True when what the harness sees changed.
    fn act(&mut self, action: &Self::Action) -> bool;
    /// The first of `properties` broken by the current state or by the last step.
    fn broken(&self, properties: &[Self::Property]) -> Option<Self::Property>;
    /// The first of `properties` that must hold once the fair actions have run out, and
    /// does not.
    fn unfinished(&self, properties: &[Self::Property]) -> Option<Self::Property>;
    /// What the harness sees, for the counterexample.
    fn state(&self) -> String;
}

/// What to search: the specification's worlds, its actions and the fair ones.
pub(crate) struct Search<W, A> {
    pub spec: &'static str,
    pub worlds: Vec<W>,
    pub actions: Vec<A>,
    pub fair: Vec<A>,
}

/// How a run chooses its steps: drawn from the allowed actions, or given.
#[derive(Clone, Copy)]
enum Script<'a, A> {
    Draws(&'a [Index]),
    Steps(&'a [A]),
}

impl<W, A> Search<W, A>
where
    W: Clone + Debug + 'static,
    A: Clone + Debug + 'static,
{
    /// Look for a run that breaks one of `properties`. `make` builds a fresh system in its
    /// starting state for each run.
    pub fn run<D>(
        &self,
        properties: &[D::Property],
        make: impl Fn(&W) -> D,
    ) -> Result<(), Counterexample>
    where
        D: Driver<Action = A>,
    {
        let config = Config {
            cases: CASES,
            failure_persistence: None,
            ..Config::default()
        };
        let mut runner =
            TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
        let strategy = (
            select(self.worlds.clone()),
            vec(any::<Index>(), 0..=LONGEST),
        );
        let outcome = runner.run(&strategy, |(world, draws)| {
            self.play(&world, Script::Draws(&draws), properties, &make)
                .1
                .map_err(|found| TestCaseError::fail(found.property))
        });
        let (reason, (world, draws)) = match outcome {
            Ok(()) => return Ok(()),
            Err(TestError::Fail(reason, input)) => (reason, input),
            Err(TestError::Abort(reason)) => panic!("{}: the search stopped: {reason}", self.spec),
        };
        let replay = panic::catch_unwind(AssertUnwindSafe(|| {
            match self.play(&world, Script::Draws(&draws), properties, &make) {
                (steps, Err(found)) => Some(self.cut(&world, steps, found, properties, &make)),
                (_, Ok(())) => None,
            }
        }));
        Err(match replay {
            Ok(Some(found)) => found,
            // The system panicked, or broke a property once and not on replay.
            _ => Counterexample {
                spec: self.spec,
                property: reason.to_string(),
                world: self.world(&world),
                trace: Vec::new(),
                state: String::new(),
            },
        })
    }

    /// Play one run. Returns the steps taken before the fair actions, and what broke.
    fn play<D>(
        &self,
        world: &W,
        script: Script<'_, A>,
        properties: &[D::Property],
        make: &impl Fn(&W) -> D,
    ) -> (Vec<A>, Result<(), Counterexample>)
    where
        D: Driver<Action = A>,
    {
        let mut system = make(world);
        let mut steps = Vec::new();
        let mut trace = Vec::new();
        let found = |system: &D, property: D::Property, trace: Vec<String>| Counterexample {
            spec: self.spec,
            property: format!("{property:?}"),
            world: self.world(world),
            trace,
            state: system.state(),
        };

        if let Some(p) = system.broken(properties) {
            return (steps, Err(found(&system, p, trace)));
        }
        let length = match script {
            Script::Draws(draws) => draws.len(),
            Script::Steps(given) => given.len(),
        };
        for i in 0..length {
            let action = match script {
                Script::Draws(draws) => {
                    let allowed: Vec<&A> =
                        self.actions.iter().filter(|a| system.allows(a)).collect();
                    if allowed.is_empty() {
                        break;
                    }
                    (*draws[i].get(&allowed)).clone()
                }
                Script::Steps(given) if system.allows(&given[i]) => given[i].clone(),
                Script::Steps(_) => continue,
            };
            system.act(&action);
            trace.push(format!("{action:?}"));
            steps.push(action);
            if let Some(p) = system.broken(properties) {
                return (steps, Err(found(&system, p, trace)));
            }
        }
        if self.fair.is_empty() {
            return (steps, Ok(()));
        }
        for _ in 0..FAIR_ROUNDS {
            let mut moved = false;
            for action in &self.fair {
                if system.allows(action) && system.act(action) {
                    moved = true;
                    trace.push(format!("{action:?} (fair)"));
                    if let Some(p) = system.broken(properties) {
                        return (steps, Err(found(&system, p, trace)));
                    }
                }
            }
            if !moved {
                break;
            }
        }
        let result = match system.unfinished(properties) {
            Some(p) => Err(found(&system, p, trace)),
            None => Ok(()),
        };
        (steps, result)
    }

    /// Delete runs of steps, longest first, while the same property still breaks.
    fn cut<D>(
        &self,
        world: &W,
        mut steps: Vec<A>,
        mut found: Counterexample,
        properties: &[D::Property],
        make: &impl Fn(&W) -> D,
    ) -> Counterexample
    where
        D: Driver<Action = A>,
    {
        loop {
            let before = steps.len();
            let mut size = steps.len();
            while size > 0 {
                let mut at = 0;
                while at + size <= steps.len() {
                    let mut shorter = steps.clone();
                    shorter.drain(at..at + size);
                    match self.play(world, Script::Steps(&shorter), properties, make) {
                        (taken, Err(again)) if again.property == found.property => {
                            steps = taken;
                            found = again;
                        }
                        _ => at += 1,
                    }
                }
                size /= 2;
            }
            if steps.len() == before {
                return found;
            }
        }
    }

    fn world(&self, world: &W) -> Option<String> {
        (self.worlds.len() > 1).then(|| format!("{world:?}"))
    }
}
