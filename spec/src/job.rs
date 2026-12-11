//! `[Job]` One simulation job: a set of runs, one per seed, for one choice. A model call
//! inside a run can fail or be cut short, and the server can crash part-way. From
//! `spec/tla/Job.tla` (design §08 "Simulation job"). Packages 1.4 and 4.1 implement
//! [`System`].
//!
//! As first worded, a failed run was left out of the shares, and after a crash nothing
//! picked the job up. The fix: a failed run is retried on the same seed, then lands in a
//! visible "failed" bucket the shares are reported against; the job table survives a
//! restart, which re-queues every run that was in flight.

use std::collections::BTreeSet;

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Job";

pub type Seed = usize;

/// The model's size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub seeds: usize,
    /// Tries per seed, before one more for each crash.
    pub max_tries: u32,
    pub max_crashes: u32,
}

impl Config {
    /// `written.silent-drop` and `written.never-finishes`: two seeds, two tries, one crash.
    pub fn written() -> Self {
        Config {
            seeds: 2,
            max_tries: 2,
            max_crashes: 1,
        }
    }

    /// `fixed`: three seeds, two tries, two crashes.
    pub fn fixed() -> Self {
        Config {
            seeds: 3,
            max_tries: 2,
            max_crashes: 2,
        }
    }
}

/// A rule as first worded. Each has its own switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// A failed run is dropped from the shares (`Retry = FALSE`).
    DropFailed,
    /// A restart leaves runs that were in flight where they were (`Resume = FALSE`).
    NoResume,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// Every seed asked for is in the shares or shown as failed.
    NoSilentDrop,
    /// A seed is tried at most `max_tries` times, plus one for each crash.
    BoundedTries,
    /// Eventually the job finishes.
    Finishes,
}

impl Property {
    pub const ALL: &[Property] = &[
        Property::NoSilentDrop,
        Property::BoundedTries,
        Property::Finishes,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Start(Seed),
    Finish(Seed),
    Fail(Seed),
    Crash,
    Restart,
    Report,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    Queued,
    /// Running, or recorded as running by a worker that is gone.
    Running,
    Done,
    Failed,
    /// Left out without being reported: the first wording.
    Dropped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub runs: Vec<RunState>,
    /// Times each seed was started.
    pub tries: Vec<u32>,
    pub finished: bool,
    /// Seeds the reported shares are built from.
    pub counted: BTreeSet<Seed>,
    /// Seeds reported as failed.
    pub shown_failed: BTreeSet<Seed>,
}

/// What a real implementation provides so these actions drive it. It holds one job with
/// every seed queued.
pub trait System {
    /// A worker takes seed `s` from the queue.
    fn start(&mut self, s: Seed);
    /// Seed `s`'s run completes.
    fn finish(&mut self, s: Seed);
    /// A model call in seed `s`'s run fails, is refused or is cut short.
    fn fail(&mut self, s: Seed);
    /// The server dies. Workers go with it.
    fn crash(&mut self);
    /// The server starts again.
    fn restart(&mut self);
    /// The job reports its shares, if every seed has an end.
    fn report(&mut self);
    fn observe(&self) -> Observation;
}

/// Look for a run of `config` that breaks one of `properties`, on a fresh system from
/// `make` for each run.
pub fn check<T: System>(
    config: &Config,
    properties: &[Property],
    make: impl Fn(&Config) -> T,
) -> Result<(), Counterexample> {
    let seeds = 0..config.seeds;
    let mut actions = vec![Action::Crash, Action::Restart, Action::Report];
    actions.extend(seeds.clone().map(Action::Start));
    actions.extend(seeds.clone().map(Action::Finish));
    actions.extend(seeds.clone().map(Action::Fail));
    let mut fair = vec![Action::Restart, Action::Report];
    fair.extend(seeds.clone().map(Action::Start));
    fair.extend(seeds.map(Action::Finish));
    let search = Search {
        spec: SPEC,
        worlds: vec![()],
        actions,
        fair,
    };
    search.run(properties, |_| Drive::new(config, make(config)))
}

/// The environment: whether the server is down, and how often it has crashed.
struct Drive<T> {
    system: T,
    seen: Observation,
    config: Config,
    down: bool,
    crashes: u32,
}

impl<T: System> Drive<T> {
    fn new(config: &Config, system: T) -> Self {
        Drive {
            seen: system.observe(),
            system,
            config: config.clone(),
            down: false,
            crashes: 0,
        }
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        match action {
            Action::Restart => self.down,
            // A server that is down does nothing.
            _ if self.down => false,
            Action::Crash => !self.seen.finished && self.crashes < self.config.max_crashes,
            _ => true,
        }
    }

    fn act(&mut self, action: &Action) -> bool {
        let before = (self.down, self.seen.clone());
        match *action {
            Action::Restart => {
                self.down = false;
                self.system.restart();
            }
            Action::Crash => {
                self.down = true;
                self.crashes += 1;
                self.system.crash();
            }
            Action::Start(s) => self.system.start(s),
            Action::Finish(s) => self.system.finish(s),
            Action::Fail(s) => self.system.fail(s),
            Action::Report => self.system.report(),
        }
        self.seen = self.system.observe();
        before != (self.down, self.seen.clone())
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        let seen = &self.seen;
        let bound = self.config.max_tries + self.config.max_crashes;
        properties.iter().copied().find(|p| match p {
            Property::NoSilentDrop => {
                let reported: BTreeSet<Seed> =
                    seen.counted.union(&seen.shown_failed).copied().collect();
                seen.finished && reported.len() != self.config.seeds
            }
            Property::BoundedTries => seen.tries.iter().any(|&n| n > bound),
            Property::Finishes => false,
        })
    }

    fn unfinished(&self, properties: &[Property]) -> Option<Property> {
        properties
            .iter()
            .copied()
            .find(|p| *p == Property::Finishes && !self.seen.finished)
    }

    fn state(&self) -> String {
        format!("down {}, {:?}", self.down, self.seen)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Queued,
    Running,
    Orphan,
    Done,
    Failed,
    Dropped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JobState {
    Running,
    Down,
    Finished,
}

/// The reference implementation: `Job.tla` with one switch per flaw.
#[derive(Clone, Debug)]
pub struct Model {
    retry: bool,
    resume: bool,
    max_tries: u32,
    st: Vec<St>,
    tries: Vec<u32>,
    job: JobState,
    crashes: u32,
    counted: BTreeSet<Seed>,
    shown_failed: BTreeSet<Seed>,
}

impl Model {
    pub fn new(config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            retry: !flaws.contains(&Flaw::DropFailed),
            resume: !flaws.contains(&Flaw::NoResume),
            max_tries: config.max_tries,
            st: vec![St::Queued; config.seeds],
            tries: vec![0; config.seeds],
            job: JobState::Running,
            crashes: 0,
            counted: BTreeSet::new(),
            shown_failed: BTreeSet::new(),
        }
    }

    fn running(&self) -> bool {
        self.job == JobState::Running
    }
}

impl System for Model {
    fn start(&mut self, s: Seed) {
        if self.running() && self.st[s] == St::Queued {
            self.st[s] = St::Running;
            self.tries[s] += 1;
        }
    }

    fn finish(&mut self, s: Seed) {
        if self.running() && self.st[s] == St::Running {
            self.st[s] = St::Done;
        }
    }

    fn fail(&mut self, s: Seed) {
        if self.running() && self.st[s] == St::Running {
            self.st[s] = if !self.retry {
                St::Dropped
            } else if self.tries[s] < self.max_tries + self.crashes {
                St::Queued
            } else {
                St::Failed
            };
        }
    }

    fn crash(&mut self) {
        if self.running() {
            self.job = JobState::Down;
            self.crashes += 1;
            for st in &mut self.st {
                if *st == St::Running {
                    *st = St::Orphan;
                }
            }
        }
    }

    fn restart(&mut self) {
        if self.job == JobState::Down {
            self.job = JobState::Running;
            if self.resume {
                for st in &mut self.st {
                    if *st == St::Orphan {
                        *st = St::Queued;
                    }
                }
            }
        }
    }

    fn report(&mut self) {
        let ended = |st: &St| matches!(st, St::Done | St::Failed | St::Dropped);
        if self.running() && self.st.iter().all(ended) {
            self.job = JobState::Finished;
            let with = |want: St| (0..self.st.len()).filter(|&s| self.st[s] == want).collect();
            self.counted = with(St::Done);
            self.shown_failed = with(St::Failed);
        }
    }

    fn observe(&self) -> Observation {
        Observation {
            runs: self
                .st
                .iter()
                .map(|st| match st {
                    St::Queued => RunState::Queued,
                    St::Running | St::Orphan => RunState::Running,
                    St::Done => RunState::Done,
                    St::Failed => RunState::Failed,
                    St::Dropped => RunState::Dropped,
                })
                .collect(),
            tries: self.tries.clone(),
            finished: self.job == JobState::Finished,
            counted: self.counted.clone(),
            shown_failed: self.shown_failed.clone(),
        }
    }
}
