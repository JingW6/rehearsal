//! `[Revise]` Two changes that can be undone: a card edit (kept if replay passes, rolled
//! back when live skill is lost) and a behaviour class (promoted when the next class
//! scores better, demoted when it scores worse). An undone change must not come straight
//! back. From `spec/tla/Revise.tla` (design §08 "Card edit", "Behaviour class").
//! Package 3.2 implements [`System`].
//!
//! As first worded, a rolled-back edit could be applied again on the same evidence, and a
//! class could promote, demote and promote again on noise. The fix: a rolled-back edit
//! is remembered and needs new evidence, and no promotion comes within the dwell of a
//! demotion.

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Revise";

/// The model's size and its dwell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// How many times new evidence can arrive.
    pub max_evidence: u32,
    pub weeks: u32,
    /// Weeks after a demotion before a promotion.
    pub dwell: u32,
}

impl Config {
    /// `written.edit-loop` and `written.flap`: evidence twice, four weeks, a dwell of two.
    pub fn written() -> Self {
        Config {
            max_evidence: 2,
            weeks: 4,
            dwell: 2,
        }
    }

    /// `fixed`: the same size.
    pub fn fixed() -> Self {
        Config::written()
    }
}

/// A rule as first worded. Each has its own switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// A rolled-back edit can be applied again on the same evidence (`UseMemo = FALSE`).
    NoMemo,
    /// A class can be promoted straight after a demotion (`UseDwell = FALSE`).
    NoDwell,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// An edit is applied at most once on the same evidence.
    AppliedOncePerEvidence,
    /// No promotion within the dwell of a demotion.
    NoFlap,
}

impl Property {
    pub const ALL: &[Property] = &[Property::AppliedOncePerEvidence, Property::NoFlap];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewEvidence,
    NextWeek,
    /// An edit proposed from the current evidence passes its replay.
    EditPasses,
    /// The applied edit loses live skill.
    EditLoses,
    /// The next class up scores better.
    ClassBeats,
    /// The current class falls below the one under it.
    ClassFalls,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// The edit is applied to the card.
    pub applied: bool,
    /// The behaviour class: 1 assumed, 2 fitted, 3 voice.
    pub class: u8,
}

/// What a real implementation provides so these actions drive it. It holds one card edit
/// and one behaviour, starting assumed.
pub trait System {
    /// New evidence arrives for the card.
    fn new_evidence(&mut self);
    /// A week passes.
    fn next_week(&mut self);
    /// An edit proposed from the current evidence passes its replay gate.
    fn edit_passes(&mut self);
    /// The applied edit does worse over the next settled forecasts.
    fn edit_loses(&mut self);
    /// The next behaviour class up scores better than the current one.
    fn class_beats(&mut self);
    /// The current class scores below the one under it.
    fn class_falls(&mut self);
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
        actions: vec![
            Action::NewEvidence,
            Action::NextWeek,
            Action::EditPasses,
            Action::EditLoses,
            Action::ClassBeats,
            Action::ClassFalls,
        ],
        fair: vec![],
    };
    search.run(properties, |_| Drive::new(config, make(config)))
}

/// The environment: the evidence, the week, and what the harness has seen happen.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Env {
    evidence: u32,
    week: u32,
    /// For each evidence version, the times the edit went from off to on.
    applies: Vec<u32>,
    last_demote: u32,
    flap: bool,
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
                evidence: 0,
                week: 1,
                applies: vec![0; config.max_evidence as usize + 1],
                last_demote: 0,
                flap: false,
            },
        }
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        match action {
            Action::NewEvidence => self.env.evidence < self.config.max_evidence,
            Action::NextWeek => self.env.week < self.config.weeks,
            // The model's bound: an edit is applied at most twice on one evidence.
            Action::EditPasses => self.env.applies[self.env.evidence as usize] < 2,
            Action::EditLoses | Action::ClassBeats | Action::ClassFalls => true,
        }
    }

    fn act(&mut self, action: &Action) -> bool {
        let before = (self.env.clone(), self.seen.clone());
        let ev = self.env.evidence as usize;
        match action {
            Action::NewEvidence => {
                self.env.evidence += 1;
                self.system.new_evidence();
            }
            Action::NextWeek => {
                self.env.week += 1;
                self.system.next_week();
            }
            Action::EditPasses => self.system.edit_passes(),
            Action::EditLoses => self.system.edit_loses(),
            Action::ClassBeats => self.system.class_beats(),
            Action::ClassFalls => self.system.class_falls(),
        }
        let now = self.system.observe();
        if now.applied && !self.seen.applied {
            self.env.applies[ev] += 1;
        }
        if now.class > self.seen.class {
            let too_soon = self.env.last_demote != 0
                && self.env.week - self.env.last_demote < self.config.dwell;
            self.env.flap |= too_soon;
        }
        if now.class < self.seen.class {
            self.env.last_demote = self.env.week;
        }
        self.seen = now;
        before != (self.env.clone(), self.seen.clone())
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        properties.iter().copied().find(|p| match p {
            Property::AppliedOncePerEvidence => self.env.applies.iter().any(|&n| n > 1),
            Property::NoFlap => self.env.flap,
        })
    }

    fn unfinished(&self, _: &[Property]) -> Option<Property> {
        None
    }

    fn state(&self) -> String {
        format!("{:?}, {:?}", self.env, self.seen)
    }
}

/// The reference implementation: `Revise.tla` with one switch per flaw.
#[derive(Clone, Debug)]
pub struct Model {
    use_memo: bool,
    use_dwell: bool,
    dwell: u32,
    evidence: u32,
    applied: bool,
    /// Evidence versions on which an edit was rolled back.
    memo: std::collections::BTreeSet<u32>,
    week: u32,
    class: u8,
    last_demote: u32,
}

impl Model {
    pub fn new(config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            use_memo: !flaws.contains(&Flaw::NoMemo),
            use_dwell: !flaws.contains(&Flaw::NoDwell),
            dwell: config.dwell,
            evidence: 0,
            applied: false,
            memo: Default::default(),
            week: 1,
            class: 1,
            last_demote: 0,
        }
    }

    fn too_soon(&self) -> bool {
        self.last_demote != 0 && self.week - self.last_demote < self.dwell
    }
}

impl System for Model {
    fn new_evidence(&mut self) {
        self.evidence += 1;
    }

    fn next_week(&mut self) {
        self.week += 1;
    }

    fn edit_passes(&mut self) {
        if !self.applied && !(self.use_memo && self.memo.contains(&self.evidence)) {
            self.applied = true;
        }
    }

    fn edit_loses(&mut self) {
        if self.applied {
            self.applied = false;
            if self.use_memo {
                self.memo.insert(self.evidence);
            }
        }
    }

    fn class_beats(&mut self) {
        if self.class < 3 && !(self.use_dwell && self.too_soon()) {
            self.class += 1;
        }
    }

    fn class_falls(&mut self) {
        // Lost skill demotes at once, with no wait.
        if self.class > 1 {
            self.class -= 1;
            self.last_demote = self.week;
        }
    }

    fn observe(&self) -> Observation {
        Observation {
            applied: self.applied,
            class: self.class,
        }
    }
}
