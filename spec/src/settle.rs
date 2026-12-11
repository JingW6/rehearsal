//! `[Settle]` One forecast, "a reply arrives by time D". Silence is an outcome, so the
//! forecast is scored when the window closes, and a reply may sit in a source that has
//! not been read yet. From `spec/tla/Settle.tla` (design §08 "Forecast"). Package 2.2
//! implements [`System`].
//!
//! As first worded, silence settled when the window closed. The fix: a watermark per
//! source, silence only once every known source is read past D, void after the grace
//! period, and a correction row when a later record contradicts a resolution.

use std::collections::BTreeSet;

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Settle";

/// A source that could carry the reply, numbered from 0.
pub type Source = usize;
pub type Time = u32;

/// The model's size and its times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub sources: usize,
    /// D: the reply is due by this time.
    pub due: Time,
    /// The last time a reply can be sent.
    pub tmax: Time,
    pub grace: Time,
    /// Sources connected only after the window closed. The system does not wait for them.
    pub late: BTreeSet<Source>,
}

impl Config {
    /// `written`: two sources, D = 2, Tmax = 3, grace 1, none late.
    pub fn written() -> Self {
        Config {
            sources: 2,
            due: 2,
            tmax: 3,
            grace: 1,
            late: BTreeSet::new(),
        }
    }

    /// `watermark-only.late-source`: as `written`, with the second source late.
    pub fn written_late_source() -> Self {
        Config {
            late: BTreeSet::from([1]),
            ..Config::written()
        }
    }

    /// `fixed`: three sources, D = 2, Tmax = 4, grace 1, none late.
    pub fn fixed() -> Self {
        Config {
            sources: 3,
            due: 2,
            tmax: 4,
            grace: 1,
            late: BTreeSet::new(),
        }
    }

    /// `fixed.late-source`: as `fixed`, with the third source late.
    pub fn fixed_late_source() -> Self {
        Config {
            late: BTreeSet::from([2]),
            ..Config::fixed()
        }
    }

    fn horizon(&self) -> Time {
        self.tmax + self.grace + 1
    }
}

/// A rule as first worded. Each has its own switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// Silence settles when the window closes, whatever has been read (`UseWatermark = FALSE`).
    NoWatermark,
    /// A later record that contradicts a resolution changes nothing (`UseCorrection = FALSE`).
    NoCorrection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// "Silence" only when no reply came in time, "yes" only when one did.
    Truthful,
    /// With late sources, the most that can be promised: "yes" is true, and "silence" is
    /// true once every source has been read past D.
    TruthfulOnceRead,
    /// Eventually the forecast is settled or void.
    Closes,
}

impl Property {
    pub const ALL: &[Property] = &[
        Property::Truthful,
        Property::TruthfulOnceRead,
        Property::Closes,
    ];
}

/// The world: whether a reply is sent, in which source and when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum World {
    NoReply,
    Reply { source: Source, at: Time },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Tick,
    /// Source `s` is read up to time `t`.
    Read(Source, Time),
    /// The settle pass.
    Settle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution {
    Open,
    Yes,
    Silence,
    Void,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// The forecast's resolution, after any correction row.
    pub resolution: Resolution,
}

/// What a real implementation provides so these actions drive it. It is built for one
/// forecast due at `config.due`, with `config.late` the sources it does not wait for.
pub trait System {
    /// The clock moves on one step.
    fn tick(&mut self);
    /// Source `s` is read up to time `t`. `reply` is the time of the reply when the source
    /// holds it at or before `t`.
    fn read(&mut self, s: Source, t: Time, reply: Option<Time>);
    /// The settle pass: settle "yes", "silence" or void if the rules allow it now.
    fn settle(&mut self);
    fn observe(&self) -> Observation;
}

/// Look for a run of `config` that breaks one of `properties`, on a fresh system from
/// `make` for each run, in every world.
pub fn check<T: System>(
    config: &Config,
    properties: &[Property],
    make: impl Fn(&Config) -> T,
) -> Result<(), Counterexample> {
    let mut worlds = vec![World::NoReply];
    for source in 0..config.sources {
        worlds.extend((1..=config.tmax).map(|at| World::Reply { source, at }));
    }
    let mut actions = vec![Action::Tick, Action::Settle];
    for s in 0..config.sources {
        actions.extend((1..=config.horizon()).map(|t| Action::Read(s, t)));
    }
    let search = Search {
        spec: SPEC,
        worlds,
        actions,
        fair: vec![Action::Tick, Action::Settle],
    };
    search.run(properties, |world| Drive::new(config, *world, make(config)))
}

/// The environment: the world, the clock and how far each source has been read.
struct Drive<T> {
    system: T,
    seen: Observation,
    config: Config,
    world: World,
    now: Time,
    read_to: Vec<Time>,
}

impl<T: System> Drive<T> {
    fn new(config: &Config, world: World, system: T) -> Self {
        Drive {
            seen: system.observe(),
            system,
            config: config.clone(),
            world,
            now: 0,
            read_to: vec![0; config.sources],
        }
    }

    /// A reply was sent in time.
    fn truth(&self) -> bool {
        matches!(self.world, World::Reply { at, .. } if at <= self.config.due)
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        match *action {
            Action::Tick => self.now < self.config.horizon(),
            // A source is read forwards, and not past now.
            Action::Read(s, t) => t > self.read_to[s] && t <= self.now,
            Action::Settle => true,
        }
    }

    fn act(&mut self, action: &Action) -> bool {
        match *action {
            Action::Tick => {
                self.now += 1;
                self.system.tick();
            }
            Action::Read(s, t) => {
                self.read_to[s] = t;
                let reply = match self.world {
                    World::Reply { source, at } if source == s && at <= t => Some(at),
                    _ => None,
                };
                self.system.read(s, t, reply);
            }
            Action::Settle => self.system.settle(),
        }
        let before = std::mem::replace(&mut self.seen, self.system.observe());
        // A tick or a read moves the environment itself.
        *action != Action::Settle || before != self.seen
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        let res = self.seen.resolution;
        let truth = self.truth();
        properties.iter().copied().find(|p| match p {
            Property::Truthful => {
                (res == Resolution::Silence && truth) || (res == Resolution::Yes && !truth)
            }
            Property::TruthfulOnceRead => {
                let all_read = self.read_to.iter().all(|&wm| wm >= self.config.due);
                (res == Resolution::Yes && !truth)
                    || (res == Resolution::Silence && all_read && truth)
            }
            Property::Closes => false,
        })
    }

    fn unfinished(&self, properties: &[Property]) -> Option<Property> {
        properties
            .iter()
            .copied()
            .find(|p| *p == Property::Closes && self.seen.resolution == Resolution::Open)
    }

    fn state(&self) -> String {
        format!(
            "now {}, sources read to {:?}, {:?}",
            self.now, self.read_to, self.seen
        )
    }
}

/// The reference implementation: `Settle.tla` with one switch per flaw.
#[derive(Clone, Debug)]
pub struct Model {
    use_watermark: bool,
    use_correction: bool,
    due: Time,
    grace: Time,
    known: BTreeSet<Source>,
    now: Time,
    wm: Vec<Time>,
    /// When the reply that was read was sent.
    got: Option<Time>,
    res: Resolution,
}

impl Model {
    pub fn new(config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            use_watermark: !flaws.contains(&Flaw::NoWatermark),
            use_correction: !flaws.contains(&Flaw::NoCorrection),
            due: config.due,
            grace: config.grace,
            known: (0..config.sources)
                .filter(|s| !config.late.contains(s))
                .collect(),
            now: 0,
            wm: vec![0; config.sources],
            got: None,
            res: Resolution::Open,
        }
    }

    fn in_window(&self) -> bool {
        self.got.is_some_and(|at| at <= self.due)
    }

    fn known_read_past_due(&self) -> bool {
        self.known.iter().all(|&s| self.wm[s] >= self.due)
    }
}

impl System for Model {
    fn tick(&mut self) {
        self.now += 1;
    }

    fn read(&mut self, s: Source, t: Time, reply: Option<Time>) {
        self.wm[s] = t;
        if let Some(at) = reply {
            self.got = Some(at);
            // The silence row stays; a correction row supersedes it.
            if self.use_correction && self.res == Resolution::Silence && at <= self.due {
                self.res = Resolution::Yes;
            }
        }
    }

    fn settle(&mut self) {
        if self.res != Resolution::Open {
            return;
        }
        if self.in_window() {
            self.res = Resolution::Yes;
        } else if self.now > self.due && (!self.use_watermark || self.known_read_past_due()) {
            self.res = Resolution::Silence;
        } else if self.use_watermark
            && self.now > self.due + self.grace
            && !self.known_read_past_due()
        {
            self.res = Resolution::Void;
        }
    }

    fn observe(&self) -> Observation {
        Observation {
            resolution: self.res,
        }
    }
}
