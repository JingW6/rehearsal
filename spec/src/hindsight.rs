//! `[Hindsight]` Shadow forecasts must not be informed by anything that happened at or
//! after their own target. From `spec/tla/Hindsight.tla` (design §08 "Forecast").
//! Package 2.2 implements [`System`].
//!
//! Records are named by the time they happened, 1 to T, and sources sync independently,
//! so they arrive in any order once they exist. Each arrival is forecast, stored, scored
//! and used to write a new belief version. As first worded the forecast read everything
//! stored and the latest belief. The fix: the forecast reads the view as of its target's
//! event time.

use std::collections::{BTreeMap, BTreeSet};

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Hindsight";

/// A record, named by the time it happened.
pub type Record = u32;

/// The model's size: records happen at times 1 to `t`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub t: u32,
}

impl Config {
    /// `written`: T = 3.
    pub fn written() -> Self {
        Config { t: 3 }
    }

    /// `fixed`: T = 5.
    pub fn fixed() -> Self {
        Config { t: 5 }
    }
}

/// A rule as first worded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// The forecast reads everything stored and the latest belief (`AsOfView = FALSE`).
    LatestView,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// Everything a forecast read happened before its target.
    NoHindsight,
}

impl Property {
    pub const ALL: &[Property] = &[Property::NoHindsight];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Tick,
    /// Record `r` arrives.
    Arrive(Record),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// For each record forecast so far, the records its forecast read, directly or
    /// through the belief version it used.
    pub inputs: BTreeMap<Record, BTreeSet<Record>>,
}

/// What a real implementation provides so these actions drive it.
pub trait System {
    /// The clock moves on one step.
    fn tick(&mut self);
    /// Record `r` arrives. The system forecasts it before reading it, stores it, scores
    /// the forecast and writes a new belief version from it.
    fn arrive(&mut self, r: Record);
    fn observe(&self) -> Observation;
}

/// Look for a run of `config` that breaks one of `properties`, on a fresh system from
/// `make` for each run.
pub fn check<T: System>(
    config: &Config,
    properties: &[Property],
    make: impl Fn(&Config) -> T,
) -> Result<(), Counterexample> {
    let mut actions = vec![Action::Tick];
    actions.extend((1..=config.t).map(Action::Arrive));
    let search = Search {
        spec: SPEC,
        worlds: vec![()],
        actions,
        fair: vec![],
    };
    search.run(properties, |_| Drive::new(config.t, make(config)))
}

/// The environment: the clock, and which records have arrived.
struct Drive<T> {
    system: T,
    seen: Observation,
    t: u32,
    now: u32,
    arrived: BTreeSet<Record>,
}

impl<T: System> Drive<T> {
    fn new(t: u32, system: T) -> Self {
        Drive {
            seen: system.observe(),
            system,
            t,
            now: 0,
            arrived: BTreeSet::new(),
        }
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        match *action {
            Action::Tick => self.now < self.t + 1,
            // A record arrives once, and only after it happened.
            Action::Arrive(r) => !self.arrived.contains(&r) && self.now >= r,
        }
    }

    fn act(&mut self, action: &Action) -> bool {
        match *action {
            Action::Tick => {
                self.now += 1;
                self.system.tick();
            }
            Action::Arrive(r) => {
                self.arrived.insert(r);
                self.system.arrive(r);
            }
        }
        self.seen = self.system.observe();
        true
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        properties.iter().copied().find(|p| match p {
            Property::NoHindsight => self
                .seen
                .inputs
                .iter()
                .any(|(r, read)| read.iter().any(|x| x >= r)),
        })
    }

    fn unfinished(&self, _: &[Property]) -> Option<Property> {
        None
    }

    fn state(&self) -> String {
        format!("now {}, {:?}", self.now, self.seen)
    }
}

/// A belief version: the records it was built from, and when it was recorded.
#[derive(Clone, Debug)]
struct Version {
    evidence: BTreeSet<Record>,
    at: u32,
}

/// The reference implementation: `Hindsight.tla` with its switch.
#[derive(Clone, Debug)]
pub struct Model {
    as_of_view: bool,
    now: u32,
    ingested: BTreeSet<Record>,
    inputs: BTreeMap<Record, BTreeSet<Record>>,
    versions: Vec<Version>,
}

impl Model {
    pub fn new(_config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            as_of_view: !flaws.contains(&Flaw::LatestView),
            now: 0,
            ingested: BTreeSet::new(),
            inputs: BTreeMap::new(),
            versions: vec![Version {
                evidence: BTreeSet::new(),
                at: 0,
            }],
        }
    }
}

impl System for Model {
    fn tick(&mut self) {
        self.now += 1;
    }

    fn arrive(&mut self, r: Record) {
        let (version, visible) = if self.as_of_view {
            // The last version recorded before the target, and records dated before it.
            let version = self.versions.iter().rev().find(|v| v.at < r);
            let visible = self.ingested.iter().copied().filter(|&x| x < r).collect();
            (version, visible)
        } else {
            (self.versions.last(), self.ingested.clone())
        };
        let mut read: BTreeSet<Record> = visible;
        read.extend(
            version
                .expect("version 0 is recorded at 0")
                .evidence
                .iter()
                .copied(),
        );
        self.inputs.insert(r, read);
        self.ingested.insert(r);
        let mut evidence = self.versions.last().expect("never empty").evidence.clone();
        evidence.insert(r);
        self.versions.push(Version {
            evidence,
            at: self.now,
        });
    }

    fn observe(&self) -> Observation {
        Observation {
            inputs: self.inputs.clone(),
        }
    }
}
