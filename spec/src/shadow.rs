//! `[Shadow]` The app predicts whether a modelled person will reply to something you sent,
//! then scores the prediction from what happened. From `spec/tla/Shadow.tla` (design §08
//! "Forecast"). Package 2.2 implements [`System`].
//!
//! As first worded, the forecast was opened when the reply arrived: a message that never
//! got a reply never opened a forecast, so silence was never scored, and every forecast
//! that did exist was written after its answer. The fix: the forecast is opened by the
//! stimulus, your sent message.

use crate::harness::{Counterexample, Driver, Search};

pub const SPEC: &str = "Shadow";

/// Something you send to a modelled person.
pub type Stimulus = usize;
pub type Time = u32;

/// The model's size and its times.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub stimuli: usize,
    /// How long after sending a reply still counts.
    pub window: Time,
    pub tmax: Time,
}

impl Config {
    /// `written.silence-unscored` and `written.after-the-answer`: two messages, a window
    /// of 1, Tmax = 4.
    pub fn written() -> Self {
        Config {
            stimuli: 2,
            window: 1,
            tmax: 4,
        }
    }

    /// `fixed`: three messages, a window of 2, Tmax = 6.
    pub fn fixed() -> Self {
        Config {
            stimuli: 3,
            window: 2,
            tmax: 6,
        }
    }
}

/// The rule as first worded. Both written cases come from this one rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    /// The forecast is opened when the reply arrives (`OpenOn = "reply"`).
    OpenOnReply,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    /// A sent message whose window closed without a reply has a forecast.
    SilenceIsScored,
    /// No forecast is written after its answer exists (guarantee 2).
    ForecastFirst,
    /// Every sent message ends with a scored forecast.
    AllScored,
}

impl Property {
    pub const ALL: &[Property] = &[
        Property::SilenceIsScored,
        Property::ForecastFirst,
        Property::AllScored,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Tick,
    /// You send stimulus `s`.
    Send(Stimulus),
    /// The reply to `s` is read.
    Reply(Stimulus),
    /// The settle pass.
    Settle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forecast {
    None,
    Open,
    Yes,
    No,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// The forecast for each stimulus.
    pub forecasts: Vec<Forecast>,
}

/// What a real implementation provides so these actions drive it. The clock starts at 1.
pub trait System {
    /// The clock moves on one step.
    fn tick(&mut self);
    /// You send stimulus `s` to a modelled person.
    fn send(&mut self, s: Stimulus);
    /// The reply to `s` is read, inside its window.
    fn reply(&mut self, s: Stimulus);
    /// The settle pass: a forecast whose window closed with no reply settles "no".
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
    let mut actions = vec![Action::Tick, Action::Settle];
    actions.extend((0..config.stimuli).map(Action::Send));
    actions.extend((0..config.stimuli).map(Action::Reply));
    let search = Search {
        spec: SPEC,
        worlds: vec![()],
        actions,
        fair: vec![Action::Tick, Action::Settle],
    };
    search.run(properties, |_| Drive::new(config, make(config)))
}

/// The environment: the clock, what you sent and when, and what was answered.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Env {
    now: Time,
    /// When each stimulus was sent; 0 for not yet.
    sent_at: Vec<Time>,
    replied: Vec<bool>,
    /// The forecast for each stimulus was first written at its reply.
    late: Vec<bool>,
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
                now: 1,
                sent_at: vec![0; config.stimuli],
                replied: vec![false; config.stimuli],
                late: vec![false; config.stimuli],
            },
        }
    }
}

impl<T: System> Driver for Drive<T> {
    type Action = Action;
    type Property = Property;

    fn allows(&self, action: &Action) -> bool {
        let env = &self.env;
        let window = self.config.window;
        match *action {
            Action::Tick => env.now < self.config.tmax,
            // Only early enough that its window closes inside the model.
            Action::Send(s) => env.sent_at[s] == 0 && env.now + window < self.config.tmax,
            // A reply comes inside its window.
            Action::Reply(s) => {
                env.sent_at[s] != 0 && !env.replied[s] && env.now <= env.sent_at[s] + window
            }
            Action::Settle => true,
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
            Action::Send(s) => {
                env.sent_at[s] = env.now;
                self.system.send(s);
            }
            Action::Reply(s) => {
                env.replied[s] = true;
                env.late[s] = self.seen.forecasts[s] == Forecast::None;
                self.system.reply(s);
            }
            Action::Settle => self.system.settle(),
        }
        self.seen = self.system.observe();
        before != (self.env.clone(), self.seen.clone())
    }

    fn broken(&self, properties: &[Property]) -> Option<Property> {
        let env = &self.env;
        properties.iter().copied().find(|p| match p {
            Property::SilenceIsScored => (0..env.sent_at.len()).any(|s| {
                let closed = env.sent_at[s] != 0
                    && !env.replied[s]
                    && env.now > env.sent_at[s] + self.config.window;
                closed && self.seen.forecasts[s] == Forecast::None
            }),
            Property::ForecastFirst => env.late.iter().any(|&late| late),
            Property::AllScored => false,
        })
    }

    fn unfinished(&self, properties: &[Property]) -> Option<Property> {
        let all_scored = (0..self.env.sent_at.len()).all(|s| {
            self.env.sent_at[s] == 0
                || matches!(self.seen.forecasts[s], Forecast::Yes | Forecast::No)
        });
        properties
            .iter()
            .copied()
            .find(|p| *p == Property::AllScored && !all_scored)
    }

    fn state(&self) -> String {
        format!("{:?}, {:?}", self.env, self.seen)
    }
}

/// The reference implementation: `Shadow.tla` with its switch.
#[derive(Clone, Debug)]
pub struct Model {
    open_on_stimulus: bool,
    window: Time,
    now: Time,
    sent_at: Vec<Time>,
    replied: Vec<bool>,
    fc: Vec<Forecast>,
}

impl Model {
    pub fn new(config: &Config, flaws: &[Flaw]) -> Self {
        Model {
            open_on_stimulus: !flaws.contains(&Flaw::OpenOnReply),
            window: config.window,
            now: 1,
            sent_at: vec![0; config.stimuli],
            replied: vec![false; config.stimuli],
            fc: vec![Forecast::None; config.stimuli],
        }
    }
}

impl System for Model {
    fn tick(&mut self) {
        self.now += 1;
    }

    fn send(&mut self, s: Stimulus) {
        self.sent_at[s] = self.now;
        if self.open_on_stimulus {
            self.fc[s] = Forecast::Open;
        }
    }

    fn reply(&mut self, s: Stimulus) {
        self.replied[s] = true;
        self.fc[s] = Forecast::Yes;
    }

    fn settle(&mut self) {
        for s in 0..self.fc.len() {
            let closed = self.now > self.sent_at[s] + self.window;
            if self.fc[s] == Forecast::Open && !self.replied[s] && closed {
                self.fc[s] = Forecast::No;
            }
        }
    }

    fn observe(&self) -> Observation {
        Observation {
            forecasts: self.fc.clone(),
        }
    }
}
