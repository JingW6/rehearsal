//! `[Sync]` A connector fetches a record, stores it and moves its cursor, and can crash
//! between any two steps. The same real item can also arrive by a second route. From
//! `spec/tla/Sync.tla` (design §08 "Source sync"). Package 2.1 implements [`System`].
//!
//! As first worded the cursor was saved before the record, and a record's identity was
//! its route. The fix: record and cursor commit in one transaction, and identity is a
//! content key, so one item by two routes is one record.
//!
//! `Sync.tla` also has a "write first" order. Its only use is the `written.two-routes`
//! case, to show the route key on its own; here that flaw has its own switch, so that test
//! runs with the corrected order.

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Sync";

/// A way the same items reach the app: an API, an export file, an agent hand-off.
pub type Route = usize;
/// A real item in the source, numbered 1, 2, … in source order.
pub type Item = u32;

/// The model's size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub items: u32,
    pub routes: usize,
}

impl Config {
    /// `written.cursor-first`: two items, one route.
    pub fn written_cursor_first() -> Self {
        Config {
            items: 2,
            routes: 1,
        }
    }

    /// `written.two-routes`: two items, two routes.
    pub fn written_two_routes() -> Self {
        Config {
            items: 2,
            routes: 2,
        }
    }

    /// `fixed`: three items, three routes.
    pub fn fixed() -> Self {
        Config {
            items: 3,
            routes: 3,
        }
    }
}

/// A rule as first worded. Each has its own switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// The cursor moves, then the record is written (`Order = "cursor_first"`).
    CursorFirst,
    /// A record is keyed by its route, not by what it is (`ContentKey = FALSE`).
    RouteKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// Every item at or before an idle route's cursor is stored. (`Sync.tla` asks for
    /// the route's own record; under the content key that is the item's record, so the
    /// two agree on the corrected rules.)
    NoLoss,
    /// No item becomes evidence twice.
    CountedOnce,
}

impl Property {
    pub const ALL: &[Property] = &[Property::NoLoss, Property::CountedOnce];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Route `r` takes its next step.
    Step(Route),
    /// Route `r`'s process dies with a fetch in hand.
    Crash(Route),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// Each route's cursor: the last item it has moved past.
    pub cursor: Vec<Item>,
    /// Each route: true when it holds no fetched item.
    pub idle: Vec<bool>,
    /// For item `i`, at index `i - 1`: how many records in the store hold it.
    pub records: Vec<u32>,
}

/// What a real implementation provides so these actions drive it.
pub trait System {
    /// Route `r` takes its next step: fetch the item after its cursor, or store what it
    /// fetched and move its cursor.
    fn step(&mut self, r: Route);
    /// Route `r`'s process dies. What it fetched and did not commit is gone.
    fn crash(&mut self, r: Route);
    fn observe(&self) -> Observation;
}

/// Look for a run of `config` that breaks one of `properties`, on a fresh system from
/// `make` for each run.
pub fn check<T: System>(
    config: &Config,
    properties: &[Property],
    make: impl Fn(&Config) -> T,
) -> Result<(), Counterexample> {
    let routes = 0..config.routes;
    let mut actions: Vec<Action> = routes.clone().map(Action::Step).collect();
    actions.extend(routes.map(Action::Crash));
    let search = Search {
        spec: SPEC,
        worlds: vec![()],
        actions,
        fair: vec![],
    };
    search.run(properties, |_| Drive::new(make(config)))
}

struct Drive<T> {
    system: T,
    seen: Observation,
}

impl<T: System> Drive<T> {
    fn new(system: T) -> Self {
        Drive {
            seen: system.observe(),
            system,
        }
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        match *action {
            Action::Step(_) => true,
            // A crash that matters: the route holds a fetched item.
            Action::Crash(r) => !self.seen.idle[r],
        }
    }

    fn act(&mut self, action: &Action) -> bool {
        let before = self.seen.clone();
        match *action {
            Action::Step(r) => self.system.step(r),
            Action::Crash(r) => self.system.crash(r),
        }
        self.seen = self.system.observe();
        before != self.seen
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        let seen = &self.seen;
        properties.iter().copied().find(|p| match p {
            Property::NoLoss => (0..seen.idle.len()).any(|r| {
                seen.idle[r] && (1..=seen.cursor[r]).any(|i| seen.records[i as usize - 1] == 0)
            }),
            Property::CountedOnce => seen.records.iter().any(|&n| n > 1),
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
    Idle,
    Fetched,
    Advanced,
}

/// The reference implementation: `Sync.tla` with one switch per flaw.
#[derive(Clone, Debug)]
pub struct Model {
    cursor_first: bool,
    content_key: bool,
    items: u32,
    cursor: Vec<Item>,
    pc: Vec<Pc>,
    batch: Vec<Item>,
    /// Keys in the store: the item, and the route when identity is the route.
    store: std::collections::BTreeSet<(Option<Route>, Item)>,
    counted: Vec<u32>,
}

impl Model {
    pub fn new(config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            cursor_first: flaws.contains(&Flaw::CursorFirst),
            content_key: !flaws.contains(&Flaw::RouteKey),
            items: config.items,
            cursor: vec![0; config.routes],
            pc: vec![Pc::Idle; config.routes],
            batch: vec![0; config.routes],
            store: Default::default(),
            counted: vec![0; config.items as usize],
        }
    }

    fn put(&mut self, r: Route) {
        let item = self.batch[r];
        let key = (if self.content_key { None } else { Some(r) }, item);
        if self.store.insert(key) {
            self.counted[item as usize - 1] += 1;
        }
    }
}

impl System for Model {
    fn step(&mut self, r: Route) {
        match self.pc[r] {
            // Fetch
            Pc::Idle if self.cursor[r] < self.items => {
                self.batch[r] = self.cursor[r] + 1;
                self.pc[r] = Pc::Fetched;
            }
            Pc::Idle => {}
            // Cursor1: the cursor moves first
            Pc::Fetched if self.cursor_first => {
                self.cursor[r] = self.batch[r];
                self.pc[r] = Pc::Advanced;
            }
            // Atomic: record and cursor in one step
            Pc::Fetched => {
                self.put(r);
                self.cursor[r] = self.batch[r];
                self.batch[r] = 0;
                self.pc[r] = Pc::Idle;
            }
            // Cursor2: then the record
            Pc::Advanced => {
                self.put(r);
                self.batch[r] = 0;
                self.pc[r] = Pc::Idle;
            }
        }
    }

    fn crash(&mut self, r: Route) {
        self.pc[r] = Pc::Idle;
        self.batch[r] = 0;
    }

    fn observe(&self) -> Observation {
        Observation {
            cursor: self.cursor.clone(),
            idle: self.pc.iter().map(|pc| *pc == Pc::Idle).collect(),
            records: self.counted.clone(),
        }
    }
}
