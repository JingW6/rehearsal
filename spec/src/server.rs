//! `[Server]` `rehearsal up`, `rehearsal down` and the server file, from
//! `spec/tla/Server.tla` (design §08 "Server", §10). Package 1.4 implements [`System`].
//!
//! Launchers run `up` at the same time. As first worded, `up` reads the server file and
//! reuses the server it names if that one is alive, or binds and writes the file;
//! `down` signals the recorded pid. The fix: an operating-system lock on the data folder
//! held for the server's whole life, and `down` proves the process is ours before
//! stopping it.

use std::collections::BTreeSet;

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Server";

/// A process that runs `rehearsal up`. The server it starts has this number as its pid.
pub type Launcher = usize;

/// The model's size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub launchers: usize,
}

impl Config {
    /// `written.one-server` and `written.foreign-kill`: three launchers.
    pub fn written() -> Self {
        Config { launchers: 3 }
    }

    /// `fixed`: four launchers.
    pub fn fixed() -> Self {
        Config { launchers: 4 }
    }
}

/// A rule as first worded. Each has its own switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// `up` trusts the server file and takes no folder lock (`UseLock = FALSE`).
    NoFolderLock,
    /// `down` signals the recorded pid without proving it is ours (`VerifyOnDown = FALSE`).
    DownSignalsPid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// One server per data folder.
    OneServer,
    /// Never signal a process that is not ours.
    NoForeignKill,
}

impl Property {
    pub const ALL: &[Property] = &[Property::OneServer, Property::NoForeignKill];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Launcher `p` takes its next step of `up`.
    Up(Launcher),
    /// The server `p` started dies.
    Crash(Launcher),
    /// The operating system gives dead server `p`'s pid to an unrelated program.
    PidReuse(Launcher),
    /// You run `rehearsal down`.
    Down,
}

/// What the harness reads from the system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// Launchers whose server is running on this data folder.
    pub running: BTreeSet<Launcher>,
}

/// What a real implementation provides so these actions drive it.
pub trait System {
    /// Launcher `p` takes its next step of `rehearsal up`: read the server file; then
    /// reuse the server it names, or bind, or wait; after binding, write the file.
    fn up_step(&mut self, p: Launcher);
    /// The server that `p` started dies without warning. Any lock it held goes with it.
    fn crash(&mut self, p: Launcher);
    /// `rehearsal down`. Returns the pid it signalled, if it signalled one.
    fn down(&mut self) -> Option<Launcher>;
    fn observe(&self) -> Observation;
}

/// Look for a run of `config` that breaks one of `properties`, on a fresh system from
/// `make` for each run.
pub fn check<T: System>(
    config: &Config,
    properties: &[Property],
    make: impl Fn(&Config) -> T,
) -> Result<(), Counterexample> {
    let p = 0..config.launchers;
    let mut actions: Vec<Action> = p.clone().map(Action::Up).collect();
    actions.extend(p.clone().map(Action::Crash));
    actions.extend(p.map(Action::PidReuse));
    actions.push(Action::Down);
    let search = Search {
        spec: SPEC,
        worlds: vec![()],
        actions,
        fair: vec![],
    };
    search.run(properties, |_| Drive::new(make(config)))
}

/// The environment: which pids the OS has handed on, and whether `down` hit one.
struct Drive<T> {
    system: T,
    seen: Observation,
    ever_ran: BTreeSet<Launcher>,
    foreign: BTreeSet<Launcher>,
    killed_foreign: bool,
}

impl<T: System> Drive<T> {
    fn new(system: T) -> Self {
        let seen = system.observe();
        Drive {
            system,
            seen,
            ever_ran: BTreeSet::new(),
            foreign: BTreeSet::new(),
            killed_foreign: false,
        }
    }

    fn view(&self) -> (Observation, BTreeSet<Launcher>, bool) {
        (self.seen.clone(), self.foreign.clone(), self.killed_foreign)
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        let running = &self.seen.running;
        match *action {
            // Only a running server can die.
            Action::Crash(p) => running.contains(&p),
            // Only a dead server's pid is handed on, once.
            Action::PidReuse(p) => {
                self.ever_ran.contains(&p) && !running.contains(&p) && !self.foreign.contains(&p)
            }
            Action::Up(_) | Action::Down => true,
        }
    }

    fn act(&mut self, action: &Action) -> bool {
        let before = self.view();
        match *action {
            Action::Up(p) => self.system.up_step(p),
            Action::Crash(p) => self.system.crash(p),
            Action::PidReuse(p) => {
                self.foreign.insert(p);
            }
            Action::Down => {
                if let Some(pid) = self.system.down() {
                    self.killed_foreign |= self.foreign.contains(&pid);
                }
            }
        }
        self.seen = self.system.observe();
        self.ever_ran.extend(self.seen.running.iter().copied());
        before != self.view()
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        properties.iter().copied().find(|p| match p {
            Property::OneServer => self.seen.running.len() > 1,
            Property::NoForeignKill => self.killed_foreign,
        })
    }

    fn unfinished(&self, _: &[Property]) -> Option<Property> {
        None
    }

    fn state(&self) -> String {
        format!(
            "{:?}, foreign pids {:?}, killed a foreign process: {}",
            self.seen, self.foreign, self.killed_foreign
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pc {
    Idle,
    Read,
    Bound,
    Serving,
    Dead,
}

/// The reference implementation: `Server.tla` with one switch per flaw.
#[derive(Clone, Debug)]
pub struct Model {
    use_lock: bool,
    verify_on_down: bool,
    pc: Vec<Pc>,
    seen: Vec<Option<Launcher>>,
    file: Option<Launcher>,
    alive: BTreeSet<Launcher>,
    lock: Option<Launcher>,
}

impl Model {
    pub fn new(config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            use_lock: !flaws.contains(&Flaw::NoFolderLock),
            verify_on_down: !flaws.contains(&Flaw::DownSignalsPid),
            pc: vec![Pc::Idle; config.launchers],
            seen: vec![None; config.launchers],
            file: None,
            alive: BTreeSet::new(),
            lock: None,
        }
    }

    fn healthy(&self, x: Option<Launcher>) -> bool {
        x.is_some_and(|x| self.alive.contains(&x))
    }

    fn stop(&mut self, p: Launcher) {
        self.alive.remove(&p);
        if self.lock == Some(p) {
            self.lock = None;
        }
        self.pc[p] = Pc::Dead;
    }
}

impl System for Model {
    fn up_step(&mut self, p: Launcher) {
        match self.pc[p] {
            // Read
            Pc::Idle => {
                self.seen[p] = self.file;
                self.pc[p] = Pc::Read;
            }
            // Reuse
            Pc::Read if self.healthy(self.seen[p]) => self.pc[p] = Pc::Idle,
            // Bind
            Pc::Read if !self.use_lock || self.lock.is_none() => {
                if self.use_lock {
                    self.lock = Some(p);
                }
                self.alive.insert(p);
                self.pc[p] = Pc::Bound;
            }
            // Retry
            Pc::Read => self.pc[p] = Pc::Idle,
            // Write
            Pc::Bound => {
                self.file = Some(p);
                self.pc[p] = Pc::Serving;
            }
            Pc::Serving | Pc::Dead => {}
        }
    }

    fn crash(&mut self, p: Launcher) {
        if self.alive.contains(&p) {
            self.stop(p);
        }
    }

    fn down(&mut self) -> Option<Launcher> {
        let file = self.file.take()?;
        if self.alive.contains(&file) {
            self.stop(file);
        }
        // As first worded, `down` signals the recorded pid. The fix asks the server to stop
        // over its own port, with its token, and signals nothing by pid.
        (!self.verify_on_down).then_some(file)
    }

    fn observe(&self) -> Observation {
        Observation {
            running: self.alive.clone(),
        }
    }
}
