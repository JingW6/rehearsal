//! `[ActionItem]` One real promise, due at D1, stated in more than one record. It may be
//! moved to D2 by agreement; a later record may show it done, or none may ever show it.
//! From `spec/tla/ActionItem.tla` (design §08 "Action item"). Package 4.4 implements
//! [`System`].
//!
//! As first worded, the same promise in two messages counted twice, an agreed new date
//! counted as broken, and an item with no later record stayed open for good. The fix: one
//! item per promise; "moved" and "released" are their own outcomes; every item ends.

use std::collections::BTreeSet;

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "ActionItem";

/// A record that states the promise.
pub type Mention = usize;
pub type Time = u32;

/// The model's size and its dates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub mentions: usize,
    /// The date first agreed.
    pub d1: Time,
    /// The date agreed instead.
    pub d2: Time,
    pub tmax: Time,
    pub grace: Time,
}

impl Config {
    /// The three written cases: two mentions, D1 = 1, D2 = 2, Tmax = 5, grace 1.
    pub fn written() -> Self {
        Config {
            mentions: 2,
            d1: 1,
            d2: 2,
            tmax: 5,
            grace: 1,
        }
    }

    /// `fixed`: the same size.
    pub fn fixed() -> Self {
        Config::written()
    }
}

/// A rule as first worded. Each has its own switch. `ActionItem.tla` turns all three with
/// one constant, `Fixed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// Each mention opens its own item.
    ItemPerMention,
    /// An agreed new date opens a second item, and the old one runs to its old date; no
    /// one can let the owner off.
    MovedIsNotAnOutcome,
    /// A late item with no later record stays late for good.
    NoEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// The one promise is tallied as kept or slipped at most once.
    CountedOnce,
    /// Done by the agreed new date is not counted as slipped.
    AgreedMoveIsNotBroken,
    /// Eventually every item has an end.
    Ends,
}

impl Property {
    pub const ALL: &[Property] = &[
        Property::CountedOnce,
        Property::AgreedMoveIsNotBroken,
        Property::Ends,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Tick,
    /// A record states the promise.
    Mention(Mention),
    /// A record agrees the new date.
    Renegotiate,
    /// A record shows the promise done.
    Done,
    /// A record lets the owner off.
    Release,
    /// The daily pass over open items.
    Review,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ItemState {
    Open,
    Late,
    Kept,
    Slipped,
    Unobserved,
    Released,
}

impl ItemState {
    fn ended(self) -> bool {
        !matches!(self, ItemState::Open | ItemState::Late)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// Every action item the system holds for the one promise.
    pub items: Vec<ItemState>,
}

/// What a real implementation provides so these actions drive it. The promise is due at
/// `config.d1`; a renegotiation agrees `config.d2`.
pub trait System {
    /// The clock moves on one step.
    fn tick(&mut self);
    /// Mention `m`, a record that states the promise, is read.
    fn mention(&mut self, m: Mention);
    /// A record that agrees the new date is read.
    fn renegotiate(&mut self);
    /// A record that shows the promise done is read.
    fn done(&mut self);
    /// A record that lets the owner off is read.
    fn release(&mut self);
    /// The daily pass: an item past its date is late; past the grace as well, it ends.
    fn review(&mut self);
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
    actions.extend((0..config.mentions).map(Action::Mention));
    actions.extend([
        Action::Renegotiate,
        Action::Done,
        Action::Release,
        Action::Review,
    ]);
    let search = Search {
        spec: SPEC,
        worlds: vec![()],
        actions,
        fair: vec![Action::Tick, Action::Review],
    };
    search.run(properties, |_| Drive::new(config, make(config)))
}

/// The environment: the clock and the records read so far.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Env {
    now: Time,
    said: BTreeSet<Mention>,
    moved: bool,
    /// When the record showing it done was read; 0 for none.
    done_at: Time,
}

struct Drive<T> {
    system: T,
    seen: Observation,
    config: Config,
    env: Env,
}

impl<T: System> Drive<T> {
    fn new(config: &Config, system: T) -> Self {
        Drive {
            seen: system.observe(),
            system,
            config: config.clone(),
            env: Env {
                now: 0,
                said: BTreeSet::new(),
                moved: false,
                done_at: 0,
            },
        }
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        let env = &self.env;
        // Before it is done, and by the first date: when a promise is stated or moved.
        let open = env.done_at == 0 && env.now <= self.config.d1;
        match *action {
            Action::Tick => env.now < self.config.tmax,
            Action::Mention(m) => open && !env.said.contains(&m),
            Action::Renegotiate => open && !env.moved && !env.said.is_empty(),
            Action::Done => env.done_at == 0 && env.now >= 1 && !env.said.is_empty(),
            Action::Release | Action::Review => true,
        }
    }

    fn act(&mut self, action: &Action) -> bool {
        let before = (self.env.clone(), self.seen.clone());
        let env = &mut self.env;
        match *action {
            Action::Tick => {
                env.now += 1;
                self.system.tick();
            }
            Action::Mention(m) => {
                env.said.insert(m);
                self.system.mention(m);
            }
            Action::Renegotiate => {
                env.moved = true;
                self.system.renegotiate();
            }
            Action::Done => {
                env.done_at = env.now;
                self.system.done();
            }
            Action::Release => self.system.release(),
            Action::Review => self.system.review(),
        }
        self.seen = self.system.observe();
        before != (self.env.clone(), self.seen.clone())
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        let items = &self.seen.items;
        let slipped = items.contains(&ItemState::Slipped);
        properties.iter().copied().find(|p| match p {
            Property::CountedOnce => {
                items
                    .iter()
                    .filter(|s| matches!(s, ItemState::Kept | ItemState::Slipped))
                    .count()
                    > 1
            }
            Property::AgreedMoveIsNotBroken => {
                let done_by_d2 = self.env.done_at != 0 && self.env.done_at <= self.config.d2;
                self.env.moved && done_by_d2 && slipped
            }
            Property::Ends => false,
        })
    }

    fn unfinished(&self, properties: &[Property]) -> Option<Property> {
        let ended = self.seen.items.iter().all(|s| s.ended());
        properties
            .iter()
            .copied()
            .find(|p| *p == Property::Ends && !ended)
    }

    fn state(&self) -> String {
        format!("{:?}, {:?}", self.env, self.seen)
    }
}

/// Which item a key names: the promise itself, one mention of it, or a renegotiation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Promise,
    Mention(Mention),
    Renegotiation,
}

/// The reference implementation: `ActionItem.tla` with one switch per flaw.
#[derive(Clone, Debug)]
pub struct Model {
    per_mention: bool,
    move_as_new: bool,
    ends: bool,
    d1: Time,
    d2: Time,
    grace: Time,
    now: Time,
    /// Items that exist, with their state and date.
    items: std::collections::BTreeMap<Key, (ItemState, Time)>,
}

impl Model {
    pub fn new(config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            per_mention: flaws.contains(&Flaw::ItemPerMention),
            move_as_new: flaws.contains(&Flaw::MovedIsNotAnOutcome),
            ends: !flaws.contains(&Flaw::NoEnd),
            d1: config.d1,
            d2: config.d2,
            grace: config.grace,
            now: 0,
            items: Default::default(),
        }
    }

    fn live(state: ItemState) -> bool {
        matches!(state, ItemState::Open | ItemState::Late)
    }
}

impl System for Model {
    fn tick(&mut self) {
        self.now += 1;
    }

    fn mention(&mut self, m: Mention) {
        let key = if self.per_mention {
            Key::Mention(m)
        } else {
            Key::Promise
        };
        self.items.entry(key).or_insert((ItemState::Open, self.d1));
    }

    fn renegotiate(&mut self) {
        if self.move_as_new {
            self.items
                .insert(Key::Renegotiation, (ItemState::Open, self.d2));
        } else {
            for (_, due) in self.items.values_mut() {
                *due = self.d2;
            }
        }
    }

    fn done(&mut self) {
        let now = self.now;
        for (state, due) in self.items.values_mut() {
            if Self::live(*state) {
                *state = if now <= *due {
                    ItemState::Kept
                } else {
                    ItemState::Slipped
                };
            }
        }
    }

    fn release(&mut self) {
        if self.move_as_new {
            return;
        }
        for (state, _) in self.items.values_mut() {
            if Self::live(*state) {
                *state = ItemState::Released;
            }
        }
    }

    fn review(&mut self) {
        let now = self.now;
        for (state, due) in self.items.values_mut() {
            if *state == ItemState::Open && now > *due {
                *state = ItemState::Late;
            }
            if self.ends && *state == ItemState::Late && now > *due + self.grace {
                *state = ItemState::Unobserved;
            }
        }
    }

    fn observe(&self) -> Observation {
        Observation {
            items: self.items.values().map(|(state, _)| *state).collect(),
        }
    }
}
