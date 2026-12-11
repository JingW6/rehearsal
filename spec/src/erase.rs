//! `[Erase]` Guarantee 1 says observed events, forecasts and scores are never edited or
//! deleted; "forget this person" is a real delete across every store; cards live in a git
//! repository that keeps history. From `spec/tla/Erase.tla` (design §08 "Erasure").
//! Package 0.2 implements [`System`].
//!
//! As first worded, append-only kept the text, and a plain delete broke the ledger and
//! replay and left copies in history, caches and indexes. The fix: append-only except
//! erasure, which removes content everywhere and leaves a content-free marker.

use std::collections::BTreeSet;

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Erase";

pub type Person = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Event,
    Forecast,
    Score,
}

/// A copy outside the rows. The design lists more: snapshots, search and vector indexes,
/// call logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    GitHistory,
    ResponseCache,
}

/// The model's size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub people: usize,
    pub max_rows: u32,
}

impl Config {
    /// The four written cases: two people, three rows.
    pub fn written() -> Self {
        Config {
            people: 2,
            max_rows: 3,
        }
    }

    /// `fixed`: the same size.
    pub fn fixed() -> Self {
        Config::written()
    }
}

/// A rule as first worded. Each has its own switch. `Erase.tla` has three modes:
/// `append_only` is [`Flaw::AppendOnly`] with the other two content flaws, and `delete` is
/// [`Flaw::DeleteRows`], [`Flaw::CopiesRemain`] and [`Flaw::RunsStayReplayable`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// Forgetting leaves the person's rows as they were.
    AppendOnly,
    /// Forgetting deletes the person's rows.
    DeleteRows,
    /// Forgetting leaves copies in history and caches.
    CopiesRemain,
    /// Runs that read the person's content stay marked replayable.
    RunsStayReplayable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// No row, copy or run names a forgotten person.
    NothingLeft,
    /// A run marked replayable read nothing that was erased.
    ReplayHonest,
    /// No row id ever disappears.
    RowsStay,
    /// The number of score rows never falls.
    ScoresStay,
}

impl Property {
    pub const ALL: &[Property] = &[
        Property::NothingLeft,
        Property::ReplayHonest,
        Property::RowsStay,
        Property::ScoresStay,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// A row of this kind about `p` is written.
    Add(Person, Kind),
    /// Content about `p` is copied to a place outside the rows.
    Copy(Person, Place),
    /// A run reads `p`'s content.
    Run(Person),
    /// "Forget this person."
    Forget(Person),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Row {
    pub id: u32,
    /// The person the row is about; `None` once erased.
    pub who: Option<Person>,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RunRecord {
    /// The person whose content the run read; `None` once erased.
    pub who: Option<Person>,
    pub replayable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub rows: Vec<Row>,
    pub copies: BTreeSet<(Person, Place)>,
    pub runs: BTreeSet<RunRecord>,
}

/// What a real implementation provides so these actions drive it.
pub trait System {
    /// A row of `kind` about person `p` is written.
    fn add(&mut self, p: Person, kind: Kind);
    /// Content about `p` is copied to `place`.
    fn copy(&mut self, p: Person, place: Place);
    /// A run reads `p`'s content, if there is any.
    fn run(&mut self, p: Person);
    /// "Forget this person."
    fn forget(&mut self, p: Person);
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
    for p in 0..config.people {
        actions.extend([Kind::Event, Kind::Forecast, Kind::Score].map(|k| Action::Add(p, k)));
        actions.extend([Place::GitHistory, Place::ResponseCache].map(|pl| Action::Copy(p, pl)));
        actions.extend([Action::Run(p), Action::Forget(p)]);
    }
    let search = Search {
        spec: SPEC,
        worlds: vec![()],
        actions,
        fair: vec![],
    };
    search.run(properties, |_| Drive::new(config.max_rows, make(config)))
}

/// The environment: who has been forgotten, and how many rows have been written.
struct Drive<T> {
    system: T,
    before: Observation,
    seen: Observation,
    max_rows: u32,
    added: u32,
    forgotten: BTreeSet<Person>,
}

impl<T: System> Drive<T> {
    fn new(max_rows: u32, system: T) -> Self {
        let seen = system.observe();
        Drive {
            before: seen.clone(),
            seen,
            system,
            max_rows,
            added: 0,
            forgotten: BTreeSet::new(),
        }
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        let (Action::Add(p, _) | Action::Copy(p, _) | Action::Run(p) | Action::Forget(p)) = *action;
        // Nothing new is written about someone forgotten.
        let about_someone_here = !self.forgotten.contains(&p);
        match action {
            Action::Add(..) => about_someone_here && self.added < self.max_rows,
            _ => about_someone_here,
        }
    }

    fn act(&mut self, action: &Action) -> bool {
        match *action {
            Action::Add(p, kind) => {
                self.added += 1;
                self.system.add(p, kind);
            }
            Action::Copy(p, place) => self.system.copy(p, place),
            Action::Run(p) => self.system.run(p),
            Action::Forget(p) => {
                self.forgotten.insert(p);
                self.system.forget(p);
            }
        }
        self.before = std::mem::replace(&mut self.seen, self.system.observe());
        matches!(action, Action::Forget(_)) || self.before != self.seen
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        let (seen, before) = (&self.seen, &self.before);
        let gone = |who: Option<Person>| who.is_some_and(|p| self.forgotten.contains(&p));
        properties.iter().copied().find(|p| match p {
            Property::NothingLeft => {
                seen.rows.iter().any(|r| gone(r.who))
                    || seen.copies.iter().any(|(p, _)| self.forgotten.contains(p))
                    || seen.runs.iter().any(|r| gone(r.who))
            }
            Property::ReplayHonest => seen
                .runs
                .iter()
                .any(|r| r.replayable && (r.who.is_none() || gone(r.who))),
            Property::RowsStay => {
                let ids: BTreeSet<u32> = seen.rows.iter().map(|r| r.id).collect();
                before.rows.iter().any(|r| !ids.contains(&r.id))
            }
            Property::ScoresStay => {
                let scores =
                    |o: &Observation| o.rows.iter().filter(|r| r.kind == Kind::Score).count();
                scores(seen) < scores(before)
            }
        })
    }

    fn unfinished(&self, _: &[Property]) -> Option<Property> {
        None
    }

    fn state(&self) -> String {
        format!("forgotten {:?}, {:?}", self.forgotten, self.seen)
    }
}

/// The reference implementation: `Erase.tla` with one switch per flaw.
#[derive(Clone, Debug)]
pub struct Model {
    append_only: bool,
    delete_rows: bool,
    copies_remain: bool,
    runs_stay_replayable: bool,
    next_id: u32,
    rows: Vec<Row>,
    copies: BTreeSet<(Person, Place)>,
    runs: BTreeSet<RunRecord>,
}

impl Model {
    pub fn new(_config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            append_only: flaws.contains(&Flaw::AppendOnly),
            delete_rows: flaws.contains(&Flaw::DeleteRows),
            copies_remain: flaws.contains(&Flaw::CopiesRemain),
            runs_stay_replayable: flaws.contains(&Flaw::RunsStayReplayable),
            next_id: 1,
            rows: Vec::new(),
            copies: BTreeSet::new(),
            runs: BTreeSet::new(),
        }
    }
}

impl System for Model {
    fn add(&mut self, p: Person, kind: Kind) {
        self.rows.push(Row {
            id: self.next_id,
            who: Some(p),
            kind,
        });
        self.next_id += 1;
    }

    fn copy(&mut self, p: Person, place: Place) {
        self.copies.insert((p, place));
    }

    fn run(&mut self, p: Person) {
        if self.rows.iter().any(|r| r.who == Some(p)) {
            self.runs.insert(RunRecord {
                who: Some(p),
                replayable: true,
            });
        }
    }

    fn forget(&mut self, p: Person) {
        if self.append_only {
            // the rows stay as they were
        } else if self.delete_rows {
            self.rows.retain(|r| r.who != Some(p));
        } else {
            // The row and a content-free marker stay.
            for r in self.rows.iter_mut().filter(|r| r.who == Some(p)) {
                r.who = None;
            }
        }
        if !self.copies_remain {
            self.copies.retain(|(q, _)| *q != p);
        }
        let keep_replayable = self.runs_stay_replayable;
        self.runs = std::mem::take(&mut self.runs)
            .into_iter()
            .map(|r| {
                if r.who == Some(p) {
                    RunRecord {
                        who: None,
                        replayable: keep_replayable && r.replayable,
                    }
                } else {
                    r
                }
            })
            .collect();
    }

    fn observe(&self) -> Observation {
        Observation {
            rows: self.rows.clone(),
            copies: self.copies.clone(),
            runs: self.runs.clone(),
        }
    }
}
