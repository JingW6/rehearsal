//! `[Trust]` A prediction is shown only where skill has been demonstrated, and packs,
//! prompts and models change version; a code pack is off until you allow it. From
//! `spec/tla/Trust.tla` (design §08 "Pack trust and code"). Package 6.2 implements
//! [`System`].
//!
//! As first worded, a badge earned by one version was shown on the next, and permission
//! given to one version ran another. The fix: a badge belongs to one question template
//! under one set-up, and code permission belongs to one commit.

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Trust";

/// The model's size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Set-up versions, and pack commits, run from 1 to this.
    pub max_version: u32,
    /// Scored forecasts needed under one set-up before its badge shows.
    pub need: u32,
}

impl Config {
    /// `written.tier` and `written.code-allow`: two versions, two scored to earn a badge.
    pub fn written() -> Self {
        Config {
            max_version: 2,
            need: 2,
        }
    }

    /// `fixed`: three versions, two scored.
    pub fn fixed() -> Self {
        Config {
            max_version: 3,
            need: 2,
        }
    }
}

/// A rule as first worded. Each has its own switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// A badge earned under any version shows (`PerFrame = FALSE`).
    BadgeFollowsPack,
    /// Permission given to any commit lets code run (`PinAllow = FALSE`).
    AllowFollowsPack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// A badge shows only when the current set-up has earned it.
    ShownMeansScoredHere,
    /// Code runs only at the commit you allowed.
    RunsOnlyAllowedCommit,
}

impl Property {
    pub const ALL: &[Property] = &[
        Property::ShownMeansScoredHere,
        Property::RunsOnlyAllowedCommit,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    SettleOne,
    Show,
    Update,
    Allow,
    StartCode,
    UpdateCode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// The badge is shown.
    pub shown: bool,
    /// The pack's code is running.
    pub running: bool,
}

/// What a real implementation provides so these actions drive it. It starts at set-up 1
/// and commit 1, with nothing scored and the code off.
pub trait System {
    /// A forecast settles and is scored under the current set-up.
    fn settle_one(&mut self);
    /// A screen asks whether to show the badge.
    fn show(&mut self);
    /// The form, model, prompts or template change: a new set-up.
    fn update(&mut self);
    /// You allow the pack's code at its current commit.
    fn allow(&mut self);
    /// The pack's code is asked to run.
    fn start_code(&mut self);
    /// A newer commit of the pack is pulled. Its code stops.
    fn update_code(&mut self);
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
            Action::SettleOne,
            Action::Show,
            Action::Update,
            Action::Allow,
            Action::StartCode,
            Action::UpdateCode,
        ],
        fair: vec![],
    };
    search.run(properties, |_| Drive::new(config, make(config)))
}

/// The environment: the set-up, what was scored under each, the commit, and the commit
/// you allowed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Env {
    version: u32,
    /// Scored forecasts per set-up, at index `version - 1`.
    scored: Vec<u32>,
    commit: u32,
    /// 0 for never.
    allowed_at: u32,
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
                version: 1,
                scored: vec![0; config.max_version as usize],
                commit: 1,
                allowed_at: 0,
            },
        }
    }

    fn scored_here(&self) -> u32 {
        self.env.scored[self.env.version as usize - 1]
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        match action {
            // The model's bound: no more than needed under one set-up.
            Action::SettleOne => self.scored_here() < self.config.need,
            Action::Update => self.env.version < self.config.max_version,
            Action::UpdateCode => self.env.commit < self.config.max_version,
            Action::Show | Action::Allow | Action::StartCode => true,
        }
    }

    fn act(&mut self, action: &Action) -> bool {
        let before = (self.env.clone(), self.seen.clone());
        match action {
            Action::SettleOne => {
                self.env.scored[self.env.version as usize - 1] += 1;
                self.system.settle_one();
            }
            Action::Show => self.system.show(),
            Action::Update => {
                self.env.version += 1;
                self.system.update();
            }
            Action::Allow => {
                self.env.allowed_at = self.env.commit;
                self.system.allow();
            }
            Action::StartCode => self.system.start_code(),
            Action::UpdateCode => {
                self.env.commit += 1;
                self.system.update_code();
            }
        }
        self.seen = self.system.observe();
        before != (self.env.clone(), self.seen.clone())
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        properties.iter().copied().find(|p| match p {
            Property::ShownMeansScoredHere => {
                self.seen.shown && self.scored_here() < self.config.need
            }
            Property::RunsOnlyAllowedCommit => {
                self.seen.running && self.env.allowed_at != self.env.commit
            }
        })
    }

    fn unfinished(&self, _: &[Property]) -> Option<Property> {
        None
    }

    fn state(&self) -> String {
        format!("{:?}, {:?}", self.env, self.seen)
    }
}

/// The reference implementation: `Trust.tla` with one switch per flaw.
#[derive(Clone, Debug)]
pub struct Model {
    per_frame: bool,
    pin_allow: bool,
    need: u32,
    version: u32,
    scored: Vec<u32>,
    shown: bool,
    commit: u32,
    allowed_at: u32,
    running: bool,
}

impl Model {
    pub fn new(config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            per_frame: !flaws.contains(&Flaw::BadgeFollowsPack),
            pin_allow: !flaws.contains(&Flaw::AllowFollowsPack),
            need: config.need,
            version: 1,
            scored: vec![0; config.max_version as usize],
            shown: false,
            commit: 1,
            allowed_at: 0,
            running: false,
        }
    }

    fn earned(&self) -> bool {
        if self.per_frame {
            self.scored[self.version as usize - 1] >= self.need
        } else {
            self.scored.iter().any(|&n| n >= self.need)
        }
    }

    fn can_run(&self) -> bool {
        if self.pin_allow {
            self.allowed_at == self.commit
        } else {
            self.allowed_at != 0
        }
    }
}

impl System for Model {
    fn settle_one(&mut self) {
        self.scored[self.version as usize - 1] += 1;
    }

    fn show(&mut self) {
        if !self.shown && self.earned() {
            self.shown = true;
        }
    }

    fn update(&mut self) {
        self.version += 1;
        if self.per_frame {
            self.shown = false;
        }
    }

    fn allow(&mut self) {
        self.allowed_at = self.commit;
    }

    fn start_code(&mut self) {
        if !self.running && self.can_run() {
            self.running = true;
        }
    }

    fn update_code(&mut self) {
        self.commit += 1;
        self.running = false;
    }

    fn observe(&self) -> Observation {
        Observation {
            shown: self.shown,
            running: self.running,
        }
    }
}
