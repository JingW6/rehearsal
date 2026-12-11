//! `[Nudge]` Items with a deadline, a daily limit on what is surfaced, one check-in meant
//! for the day before the deadline, a server that can be down, and a trigger that fires
//! on every sync while its condition holds. From `spec/tla/Nudge.tla` (design §08 "Nudge
//! and check-in"). Package 4.6 implements [`System`].
//!
//! As first worded, an item over the limit could expire unseen, a "before Friday"
//! check-in could arrive on Saturday, and one thread could raise two situations. The
//! fix: items due within a day bypass the limit as one grouped line and missed items are
//! listed; nothing is delivered after its date; one open situation per trigger and
//! subject.
//!
//! `Nudge.tla` keeps the day from ending, while the server is up on the due day, until
//! every item is surfaced. Here that is the system's own end-of-day step: it delivers what
//! is still due today as one grouped line before the day turns.

use std::collections::BTreeSet;

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Nudge";

pub type Item = usize;
pub type Day = u32;

/// The model's size and its dates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub items: usize,
    /// New items surfaced per day.
    pub limit: u32,
    /// Every item is due on this day. The check-in is meant for the day before.
    pub due_day: Day,
    pub days: Day,
}

impl Config {
    /// The three written cases: two items, limit 1, due on day 2, four days.
    pub fn written() -> Self {
        Config {
            items: 2,
            limit: 1,
            due_day: 2,
            days: 4,
        }
    }

    /// `fixed`: three items, limit 1, due on day 3, five days.
    pub fn fixed() -> Self {
        Config {
            items: 3,
            limit: 1,
            due_day: 3,
            days: 5,
        }
    }
}

/// A rule as first worded. Each has its own switch. `Nudge.tla` turns all three with
/// one constant, `Fixed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// An item over the limit waits, even when due within a day, and a missed item is
    /// not listed.
    OverLimitExpires,
    /// A server that starts after the check-in's day delivers it late.
    LateCheckIn,
    /// Each sync where the trigger's condition holds opens another situation.
    DuplicateSituation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// While the server is up, every missed deadline is listed.
    NoSilentExpiry,
    /// A check-in is never delivered on or after the date it was "before".
    CheckInBeforeDate,
    /// One open situation per trigger and subject.
    OneSituation,
}

impl Property {
    pub const ALL: &[Property] = &[
        Property::NoSilentExpiry,
        Property::CheckInBeforeDate,
        Property::OneSituation,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// A delivery batch offers item `i`.
    Surface(Item),
    /// The check-in's slot comes round.
    DeliverCheckIn,
    NextDay,
    Stop,
    Start,
    /// A sync finds the trigger's condition still holds.
    Fire,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub surfaced: BTreeSet<Item>,
    /// Items listed as missed.
    pub missed: BTreeSet<Item>,
    /// The day the check-in was delivered.
    pub check_in: Option<Day>,
    pub open_situations: u32,
}

/// What a real implementation provides so these actions drive it. It starts on day 1
/// with the server up.
pub trait System {
    /// A delivery batch offers item `i`. The daily limit applies.
    fn surface(&mut self, i: Item);
    /// The check-in's slot comes round.
    fn deliver_check_in(&mut self);
    /// The day ends.
    fn next_day(&mut self);
    /// The server stops.
    fn stop(&mut self);
    /// The server starts, and catches up on what it missed.
    fn start(&mut self);
    /// A sync finds the trigger's condition still holds for the same subject.
    fn fire(&mut self);
    fn observe(&self) -> Observation;
}

/// Look for a run of `config` that breaks one of `properties`, on a fresh system from
/// `make` for each run. A run that starts with the server down begins with `Stop`.
pub fn check<T: System>(
    config: &Config,
    properties: &[Property],
    make: impl Fn(&Config) -> T,
) -> Result<(), Counterexample> {
    let mut actions: Vec<Action> = (0..config.items).map(Action::Surface).collect();
    actions.extend([
        Action::DeliverCheckIn,
        Action::NextDay,
        Action::Stop,
        Action::Start,
        Action::Fire,
    ]);
    let search = Search {
        spec: SPEC,
        worlds: vec![()],
        actions,
        fair: vec![],
    };
    search.run(properties, |_| Drive::new(config, make(config)))
}

/// The environment: the day, and whether the server is up.
struct Drive<T> {
    system: T,
    seen: Observation,
    config: Config,
    day: Day,
    up: bool,
}

impl<T: System> Drive<T> {
    fn new(config: &Config, system: T) -> Self {
        Drive {
            seen: system.observe(),
            system,
            config: config.clone(),
            day: 1,
            up: true,
        }
    }

    /// Items whose date has passed unsurfaced.
    fn expired(&self) -> BTreeSet<Item> {
        if self.day > self.config.due_day {
            (0..self.config.items)
                .filter(|i| !self.seen.surfaced.contains(i))
                .collect()
        } else {
            BTreeSet::new()
        }
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        match action {
            // Only a running server surfaces, delivers or syncs, or stops.
            Action::Surface(_) | Action::DeliverCheckIn | Action::Fire | Action::Stop => self.up,
            Action::Start => !self.up,
            Action::NextDay => self.day < self.config.days,
        }
    }

    fn act(&mut self, action: &Action) -> bool {
        let before = (self.day, self.up, self.seen.clone());
        match *action {
            Action::Surface(i) => self.system.surface(i),
            Action::DeliverCheckIn => self.system.deliver_check_in(),
            Action::Fire => self.system.fire(),
            Action::NextDay => {
                self.system.next_day();
                self.day += 1;
            }
            Action::Stop => {
                self.up = false;
                self.system.stop();
            }
            Action::Start => {
                self.up = true;
                self.system.start();
            }
        }
        self.seen = self.system.observe();
        before != (self.day, self.up, self.seen.clone())
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        properties.iter().copied().find(|p| match p {
            Property::NoSilentExpiry => self.up && !self.expired().is_subset(&self.seen.missed),
            Property::CheckInBeforeDate => {
                self.seen.check_in.is_some_and(|d| d >= self.config.due_day)
            }
            Property::OneSituation => self.seen.open_situations > 1,
        })
    }

    fn unfinished(&self, _: &[Property]) -> Option<Property> {
        None
    }

    fn state(&self) -> String {
        format!("day {}, up {}, {:?}", self.day, self.up, self.seen)
    }
}

/// The reference implementation: `Nudge.tla` with one switch per flaw.
#[derive(Clone, Debug)]
pub struct Model {
    bypass_and_list: bool,
    on_time_check_in: bool,
    one_situation: bool,
    items: usize,
    limit: u32,
    due_day: Day,
    day: Day,
    up: bool,
    shown: u32,
    surfaced: BTreeSet<Item>,
    expired: BTreeSet<Item>,
    reported: BTreeSet<Item>,
    check_in: Option<Day>,
    open_situations: u32,
}

impl Model {
    pub fn new(config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            bypass_and_list: !flaws.contains(&Flaw::OverLimitExpires),
            on_time_check_in: !flaws.contains(&Flaw::LateCheckIn),
            one_situation: !flaws.contains(&Flaw::DuplicateSituation),
            items: config.items,
            limit: config.limit,
            due_day: config.due_day,
            day: 1,
            up: true,
            shown: 0,
            surfaced: BTreeSet::new(),
            expired: BTreeSet::new(),
            reported: BTreeSet::new(),
            check_in: None,
            open_situations: 0,
        }
    }

    fn due_within_a_day(&self) -> bool {
        self.day + 1 >= self.due_day
    }
}

impl System for Model {
    fn surface(&mut self, i: Item) {
        let room = self.shown < self.limit || (self.bypass_and_list && self.due_within_a_day());
        if self.up && !self.surfaced.contains(&i) && self.day <= self.due_day && room {
            self.surfaced.insert(i);
            self.shown += 1;
        }
    }

    fn deliver_check_in(&mut self) {
        if self.up && self.check_in.is_none() && self.day + 1 == self.due_day {
            self.check_in = Some(self.day);
        }
    }

    fn next_day(&mut self) {
        // What is due today and still waiting goes out as one grouped line.
        if self.bypass_and_list && self.up && self.day == self.due_day {
            self.shown += (0..self.items)
                .filter(|i| !self.surfaced.contains(i))
                .count() as u32;
            self.surfaced.extend(0..self.items);
        }
        self.day += 1;
        self.shown = 0;
        if self.day > self.due_day {
            self.expired = (0..self.items)
                .filter(|i| !self.surfaced.contains(i))
                .collect();
        }
        if self.bypass_and_list && self.up {
            self.reported.extend(self.expired.iter().copied());
        }
    }

    fn stop(&mut self) {
        self.up = false;
    }

    fn start(&mut self) {
        self.up = true;
        if self.bypass_and_list {
            self.reported.extend(self.expired.iter().copied());
        }
        let too_late = self.on_time_check_in && self.day >= self.due_day;
        if self.check_in.is_none() && self.due_within_a_day() && !too_late {
            self.check_in = Some(self.day);
        }
    }

    fn fire(&mut self) {
        // `openSits < 2` is the specification's bound on the state space.
        if self.up && self.open_situations < 2 {
            self.open_situations = if self.one_situation {
                1
            } else {
                self.open_situations + 1
            };
        }
    }

    fn observe(&self) -> Observation {
        Observation {
            surfaced: self.surfaced.clone(),
            missed: self.reported.clone(),
            check_in: self.check_in,
            open_situations: self.open_situations,
        }
    }
}
