//! `[Situation]` One surfaced situation with its listed choices and "do nothing". Each
//! choice carries a decision forecast, and surfacing it was itself a forecast that a
//! decision was due (the nudge), scored from what you then did. From
//! `spec/tla/Situation.tla` (design §08 "Situation and its choices"). Package 4.2
//! implements [`System`].
//!
//! As first worded, with no listed choice taken the decision forecasts never closed, and
//! dismissing then self-closing scored the nudge twice. The fix: at the deadline "do
//! nothing" is the choice taken and the other forecasts go void; a self-close voids them
//! all; the nudge is scored once, by the first closing event.

use std::collections::BTreeMap;

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Situation";

pub type Time = u32;

/// A choice: one of those listed, "do nothing", or something not listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Choice {
    Listed(usize),
    Wait,
    Other,
}

/// The model's size and its times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Choices listed, not counting "do nothing".
    pub listed: usize,
    pub deadline: Time,
    pub tmax: Time,
}

impl Config {
    /// `written.never-ends` and `written.scored-twice`: two listed choices, deadline 2,
    /// Tmax = 4.
    pub fn written() -> Self {
        Config {
            listed: 2,
            deadline: 2,
            tmax: 4,
        }
    }

    /// `fixed`: the same size.
    pub fn fixed() -> Self {
        Config::written()
    }
}

/// A rule as first worded. Each has its own switch. `Situation.tla` turns both with one
/// constant, `Fixed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// Nothing happens at the deadline, and a self-close leaves the forecasts open.
    NothingAtDeadline,
    /// Dismissing scores the nudge, and so does every self-close.
    ScoredOnEveryClose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// At most one choice's forecast settles.
    AtMostOneSettles,
    /// The nudge is scored at most once.
    NudgeScoredOnce,
    /// Eventually every choice's forecast is settled or void.
    Ends,
    /// Eventually the nudge is scored.
    NudgeGetsScored,
}

impl Property {
    pub const ALL: &[Property] = &[
        Property::AtMostOneSettles,
        Property::NudgeScoredOnce,
        Property::Ends,
        Property::NudgeGetsScored,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Tick,
    /// Your sent messages show you took this choice.
    Act(Choice),
    Dismiss,
    SelfClose,
    /// The deadline check.
    Review,
    /// The settle pass.
    Settle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fc {
    Open,
    Settled,
    Void,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// The decision forecast of each listed choice and of "do nothing".
    pub forecasts: BTreeMap<Choice, Fc>,
    /// Times the nudge has been scored.
    pub nudge_scores: u32,
}

/// What a real implementation provides so these actions drive it. It holds one shown
/// situation; the clock starts at 0.
pub trait System {
    /// The clock moves on one step.
    fn tick(&mut self);
    /// Your sent messages show you took choice `c`: a listed one, or something else.
    fn act(&mut self, c: Choice);
    /// You dismiss the situation.
    fn dismiss(&mut self);
    /// It resolves without you: someone else answered, the date moved.
    fn self_close(&mut self);
    /// The deadline check.
    fn review(&mut self);
    /// The settle pass over the choices' decision forecasts.
    fn settle(&mut self);
    fn observe(&self) -> Observation;
}

/// Look for a run of `config` that breaks one of `properties`, on a fresh system from
/// `make` for each run.
pub fn check<T: System>(
    config: &Config,
    properties: &[Property],
    make: impl Fn(&Config) -> T,
) -> Result<(), Counterexample> {
    let mut actions = vec![Action::Tick, Action::Dismiss, Action::SelfClose];
    actions.extend((0..config.listed).map(|c| Action::Act(Choice::Listed(c))));
    actions.extend([Action::Act(Choice::Other), Action::Review, Action::Settle]);
    let search = Search {
        spec: SPEC,
        worlds: vec![()],
        actions,
        fair: vec![Action::Tick, Action::Review, Action::Settle],
    };
    search.run(properties, |_| Drive::new(config.tmax, make(config)))
}

/// The environment: the clock.
struct Drive<T> {
    system: T,
    seen: Observation,
    tmax: Time,
    now: Time,
}

impl<T: System> Drive<T> {
    fn new(tmax: Time, system: T) -> Self {
        Drive {
            seen: system.observe(),
            system,
            tmax,
            now: 0,
        }
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        *action != Action::Tick || self.now < self.tmax
    }

    fn act(&mut self, action: &Action) -> bool {
        let before = (self.now, self.seen.clone());
        match *action {
            Action::Tick => {
                self.now += 1;
                self.system.tick();
            }
            Action::Act(c) => self.system.act(c),
            Action::Dismiss => self.system.dismiss(),
            Action::SelfClose => self.system.self_close(),
            Action::Review => self.system.review(),
            Action::Settle => self.system.settle(),
        }
        self.seen = self.system.observe();
        before != (self.now, self.seen.clone())
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        let seen = &self.seen;
        properties.iter().copied().find(|p| match p {
            Property::AtMostOneSettles => {
                seen.forecasts
                    .values()
                    .filter(|f| **f == Fc::Settled)
                    .count()
                    > 1
            }
            Property::NudgeScoredOnce => seen.nudge_scores > 1,
            Property::Ends | Property::NudgeGetsScored => false,
        })
    }

    fn unfinished(&self, properties: &[Property]) -> Option<Property> {
        let seen = &self.seen;
        properties.iter().copied().find(|p| match p {
            Property::Ends => seen.forecasts.values().any(|f| *f == Fc::Open),
            Property::NudgeGetsScored => seen.nudge_scores == 0,
            _ => false,
        })
    }

    fn state(&self) -> String {
        format!("now {}, {:?}", self.now, self.seen)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Card {
    Shown,
    Dismissed,
    Acted,
    SelfClosed,
    Expired,
}

/// The reference implementation: `Situation.tla` with one switch per flaw.
#[derive(Clone, Debug)]
pub struct Model {
    deadline_acts: bool,
    score_once: bool,
    deadline: Time,
    now: Time,
    taken: Option<Choice>,
    fc: BTreeMap<Choice, Fc>,
    card: Card,
    nudge_scores: u32,
}

impl Model {
    pub fn new(config: &Config, flaws: &[Flaw]) -> Self {
        let mut fc: BTreeMap<Choice, Fc> = (0..config.listed)
            .map(|c| (Choice::Listed(c), Fc::Open))
            .collect();
        fc.insert(Choice::Wait, Fc::Open);
        Model {
            deadline_acts: !flaws.contains(&Flaw::NothingAtDeadline),
            score_once: !flaws.contains(&Flaw::ScoredOnEveryClose),
            deadline: config.deadline,
            now: 0,
            taken: None,
            fc,
            card: Card::Shown,
            nudge_scores: 0,
        }
    }

    /// Still waiting for a decision.
    fn pending(&self) -> bool {
        self.taken.is_none() && matches!(self.card, Card::Shown | Card::Dismissed)
    }

    /// Choice `c` is taken: every other choice's forecast goes void.
    fn take(&mut self, c: Choice) {
        self.taken = Some(c);
        for (choice, f) in self.fc.iter_mut() {
            if *choice != c {
                *f = Fc::Void;
            }
        }
    }
}

impl System for Model {
    fn tick(&mut self) {
        self.now += 1;
    }

    fn act(&mut self, c: Choice) {
        if self.pending() && self.now <= self.deadline {
            self.take(c);
            self.card = Card::Acted;
            self.nudge_scores += 1;
        }
    }

    fn dismiss(&mut self) {
        if self.card == Card::Shown {
            self.card = Card::Dismissed;
            if !self.score_once {
                self.nudge_scores += 1;
            }
        }
    }

    fn self_close(&mut self) {
        if self.pending() && self.now <= self.deadline {
            self.card = Card::SelfClosed;
            if self.deadline_acts {
                for f in self.fc.values_mut() {
                    *f = Fc::Void;
                }
            }
            if !(self.score_once && self.nudge_scores >= 1) {
                self.nudge_scores += 1;
            }
        }
    }

    fn review(&mut self) {
        if self.deadline_acts && self.pending() && self.now > self.deadline {
            self.take(Choice::Wait);
            self.card = Card::Expired;
            self.nudge_scores = self.nudge_scores.max(1);
        }
    }

    fn settle(&mut self) {
        if let Some(f) = self.taken.and_then(|c| self.fc.get_mut(&c))
            && *f == Fc::Open
        {
            *f = Fc::Settled;
        }
    }

    fn observe(&self) -> Observation {
        Observation {
            forecasts: self.fc.clone(),
            nudge_scores: self.nudge_scores,
        }
    }
}
