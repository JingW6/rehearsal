//! The whole surface: everything a pack or a screen can call (design §03, "The whole
//! surface"). Five traits, implemented outside the kernel, and the seven verbs, which are
//! the only ways to act on the nouns.
//!
//! This file is the contract. Once merged it changes only between waves, by the owner,
//! through an issue labelled `contract`.
//!
//! Erasure is not a verb. No pack, behaviour or screen flow can call it; it is a store
//! operation behind its own command, and it is not on [`Store`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::engine::{self, Forms, Frame, Rng, Run, View, World};
use crate::ledger::{self, Correction, Forecast, Origin, Resolution, Resolved, Score, SettledBy};
use crate::nouns::{
    Belief, BeliefId, Choice, EntityId, Event, ForecastId, Input, SourceId, Time, Value,
};
use crate::questions::{
    AnswerShape, Distribution, LEVELS, Log, Quantile, Question, Reading, quantile,
};
use crate::schema::{Grounding, Target};

/// The version of this surface. A pack states the kernel range it supports.
pub const API_VERSION: &str = "0.1.0";

// ---------------------------------------------------------------------------
// The five traits

/// What makes things change. What an entity can see, a triggering event and a seeded
/// random source go in; the events it causes next come out, each with its own time.
pub trait Behaviour {
    /// An event type or a variable.
    fn governs(&self) -> &Target;
    /// Rule, fitted, voice or assumed.
    fn grounding(&self) -> Grounding;
    /// What a choice may set.
    fn settable(&self) -> &[Input];
    fn react(&self, view: &View, trigger: &Event, rng: &mut Rng) -> Vec<Event>;
}

/// Reads the world through records: a value, not yet, or void.
pub trait Observer {
    fn read(&self, log: &Log) -> Reading;
}

/// Where observed events come from. It reads, and never writes.
pub trait Source {
    /// The page after a cursor: events (each with its content key) and the next cursor,
    /// which carries the watermark.
    fn read(&self, cursor: &Cursor) -> Result<Page, SourceError>;
}

/// Three logs of events kept apart, and the ledger and the belief versions beside them:
/// append and read only.
pub trait Store {
    /// Append rows to one log in one transaction at time `at`; every row is recorded at
    /// `at`, and `at` never goes back within a log. With a cursor (the observed log only),
    /// the rows and the cursor commit together. An observed record already held under the
    /// same content key is linked, not added.
    fn append(
        &self,
        log: LogId,
        at: Time,
        rows: &[Row],
        cursor: Option<&Cursor>,
    ) -> Result<Appended, StoreError>;
    /// The rows of one log stored by the cut, in the order they were appended, and for
    /// the observed log each source's watermark as of the cut.
    fn read(&self, log: LogId, cut: &Cut) -> Result<Rows, StoreError>;
}

/// The one door to a language model. Implemented outside the kernel. A call carries no
/// tools.
pub trait ModelPort {
    fn call(&self, call: &Call) -> Result<Reply, ModelError>;
}

// ---------------------------------------------------------------------------
// What the traits carry

/// Where a row goes. The three event logs are never mixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogId {
    /// What sources and you reported.
    Observed,
    /// Drafts waiting for your yes.
    Proposed,
    /// What runs produced.
    Simulated,
    /// Forecasts, resolutions, corrections and scores.
    Ledger,
    /// Belief versions.
    Beliefs,
}

/// One appended row. Rows are moved, not copied, so the size gap between variants is
/// left alone.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Row {
    Event(Event),
    Belief(Belief),
    Forecast(Forecast),
    Resolution(Resolution),
    Correction(Correction),
    Score(Score),
}

impl Row {
    pub fn recorded_at(&self) -> Time {
        match self {
            Row::Event(e) => e.recorded_at,
            Row::Belief(b) => b.recorded_at,
            Row::Forecast(f) => f.committed_at,
            Row::Resolution(r) => r.recorded_at,
            Row::Correction(c) => c.recorded_at,
            Row::Score(s) => s.recorded_at,
        }
    }

    /// Whether this row may be appended to that log.
    pub fn belongs_in(&self, log: LogId) -> bool {
        match self {
            Row::Event(_) => matches!(log, LogId::Observed | LogId::Proposed | LogId::Simulated),
            Row::Belief(_) => log == LogId::Beliefs,
            _ => log == LogId::Ledger,
        }
    }
}

/// Read only what was stored by this time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    pub recorded_at: Time,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rows {
    pub rows: Vec<Row>,
    pub watermarks: BTreeMap<SourceId, Time>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appended {
    pub added: usize,
    pub linked: usize,
}

/// How far one source has been read: where to continue, and the source time it has
/// read up to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub source: SourceId,
    pub position: String,
    pub watermark: Time,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub events: Vec<Event>,
    pub next: Cursor,
}

/// One model call: no tools, one seed, and an optional JSON schema the reply must meet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub model: String,
    pub prompt_set: String,
    pub prompt: String,
    pub seed: u64,
    pub schema: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    pub text: String,
    pub finish_reason: String,
}

macro_rules! error {
    ($name:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $name(pub String);
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
        impl std::error::Error for $name {}
    };
}
error!(StoreError);
error!(SourceError);
error!(ModelError);

/// Why a verb did not act.
#[derive(Clone, Debug, PartialEq)]
pub enum KernelError {
    Store(StoreError),
    Source(SourceError),
    /// Something passed in breaks a rule; nothing was written.
    Refused(String),
    /// Something passed in is not well formed.
    Invalid(String),
    /// A run could not be played.
    Engine(String),
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KernelError::Store(e) => write!(f, "store: {e}"),
            KernelError::Source(e) => write!(f, "source: {e}"),
            KernelError::Refused(why) => write!(f, "refused: {why}"),
            KernelError::Invalid(why) => write!(f, "invalid: {why}"),
            KernelError::Engine(why) => write!(f, "engine: {why}"),
        }
    }
}

impl std::error::Error for KernelError {}

impl From<StoreError> for KernelError {
    fn from(e: StoreError) -> Self {
        KernelError::Store(e)
    }
}

impl From<SourceError> for KernelError {
    fn from(e: SourceError) -> Self {
        KernelError::Source(e)
    }
}

/// Finds the observer that reads a question: the kernel's predicate observer, a pack's
/// code observer or a library's judge. `None` means nothing can settle it.
pub type ObserverFor<'a> = dyn Fn(&Question) -> Option<Box<dyn Observer + 'a>> + 'a;

/// The baselines passed in to score a forecast against: named distributions in its
/// answer shape.
pub type BaselinesFor<'a> = dyn Fn(&Forecast) -> Vec<(String, Distribution)> + 'a;

/// The backtest gate on held-out forecasts, passed in by the library.
pub type Gate<'a> = dyn Fn(&Revision) -> bool + 'a;

/// The kernel's own observers: a question that settles on a predicate is read by it.
pub fn predicate_observers() -> Box<ObserverFor<'static>> {
    Box::new(|q: &Question| {
        q.predicate_observer()
            .map(|o| Box::new(o) as Box<dyn Observer>)
    })
}

// ---------------------------------------------------------------------------
// The seven verbs

/// What `observe` did.
#[derive(Clone, Debug, PartialEq)]
pub struct Observed {
    pub added: usize,
    pub linked: usize,
    pub cursor: Cursor,
}

/// **observe**: append what a source recorded to the observed log, with its cursor, in
/// one transaction. A record already held under the same content key is linked, not
/// added. Never writes to the source.
pub fn observe(
    store: &dyn Store,
    source: &dyn Source,
    cursor: &Cursor,
    now: Time,
) -> Result<Observed, KernelError> {
    let page = source.read(cursor)?;
    if page.next.source != cursor.source {
        return Err(KernelError::Invalid(
            "the page's cursor is for another source".into(),
        ));
    }
    let rows: Vec<Row> = page
        .events
        .into_iter()
        .map(|mut e| {
            e.recorded_at = now;
            Row::Event(e)
        })
        .collect();
    let done = store.append(LogId::Observed, now, &rows, Some(&page.next))?;
    Ok(Observed {
        added: done.added,
        linked: done.linked,
        cursor: page.next,
    })
}

/// **view**: state at an as-of time from observed events and beliefs dated before it and
/// stored by the caller's cut (`recorded_at`), limited to what one entity could know.
pub fn view(
    store: &dyn Store,
    world: &World,
    as_of: Time,
    recorded_at: Time,
    entity: &EntityId,
) -> Result<View, KernelError> {
    let cut = Cut { recorded_at };
    let observed = events_of(store.read(LogId::Observed, &cut)?);
    let events = engine::history(&observed, as_of, recorded_at);
    let beliefs: Vec<Belief> = store
        .read(LogId::Beliefs, &cut)?
        .rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Belief(b) => Some(b),
            _ => None,
        })
        .collect();
    engine::view_of(world, entity, as_of, &events, &beliefs)
}

/// **simulate**: play behaviours forward on the clock from a frame and a choice. One
/// seeded run; same frame, same log. A run set is [`engine::run_set`].
pub fn simulate(
    store: &dyn Store,
    world: &World,
    forms: &Forms,
    frame: &Frame,
    choice: &Choice,
) -> Result<Run, KernelError> {
    let observed = events_of(store.read(
        LogId::Observed,
        &Cut {
            recorded_at: frame.recorded_at,
        },
    )?);
    let history = engine::history(&observed, frame.as_of, frame.recorded_at);
    engine::simulate_run(world, forms, &history, frame, choice, 0)
}

/// What `ask` found over a set of logs.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    /// Shares of the runs with a value, in the question's answer shape. `None` if no run
    /// gave one.
    pub distribution: Option<Distribution>,
    /// Runs with a value, runs not yet answered by the horizon, and void runs: every run
    /// asked for is counted in one of the three.
    pub values: usize,
    pub not_yet: usize,
    pub void: usize,
}

/// **ask**: run a question's observer over many simulated logs and return a distribution
/// in the question's answer shape.
pub fn ask(
    question: &Question,
    observers: &ObserverFor,
    logs: &[Log],
) -> Result<Asked, KernelError> {
    let observer = observers(question)
        .ok_or_else(|| KernelError::Refused(format!("nothing can read {}", question.template)))?;
    let mut asked = Asked {
        distribution: None,
        values: 0,
        not_yet: 0,
        void: 0,
    };
    let mut found: Vec<Value> = Vec::new();
    for log in logs {
        match observer.read(log) {
            Reading::Value { value, .. } => found.push(value),
            Reading::NotYet => asked.not_yet += 1,
            Reading::Void(_) => asked.void += 1,
        }
    }
    asked.values = found.len();
    if found.is_empty() {
        return Ok(asked);
    }
    asked.distribution = Some(match &question.answer {
        AnswerShape::Outcomes(names) => {
            let mut p: BTreeMap<String, f64> = names.iter().map(|n| (n.clone(), 0.0)).collect();
            for v in &found {
                let share = p.get_mut(v.as_text().unwrap_or_default()).ok_or_else(|| {
                    KernelError::Invalid(format!("{v} is not an outcome of {}", question.template))
                })?;
                *share += 1.0;
            }
            p.values_mut().for_each(|s| *s /= found.len() as f64);
            Distribution::Outcomes(p)
        }
        AnswerShape::Number { unit } => {
            let mut xs: Vec<f64> = found
                .iter()
                .map(|v| {
                    v.as_number()
                        .ok_or_else(|| KernelError::Invalid(format!("{v} is not a number")))
                })
                .collect::<Result<_, _>>()?;
            xs.sort_by(f64::total_cmp);
            let points = LEVELS
                .iter()
                .map(|&level| Quantile {
                    level,
                    value: quantile(&xs, level),
                })
                .collect();
            Distribution::Quantiles {
                unit: unit.clone(),
                points,
            }
        }
    });
    Ok(asked)
}

/// **commit**: append a forecast to the ledger when its question opens: at the stimulus,
/// never when the answer arrives. A forecast nothing can settle cannot be written; one
/// that sees past its stimulus is refused; and, except for a backtest, one whose answer
/// the observed log already holds is refused.
pub fn commit(
    store: &dyn Store,
    forecast: &Forecast,
    observers: &ObserverFor,
) -> Result<(), KernelError> {
    let q = &forecast.question;
    let refuse = |why: String| Err(KernelError::Refused(why));
    let problems = forecast.distribution.problems(&q.answer);
    if !problems.is_empty() {
        return refuse(problems.join("; "));
    }
    if forecast.frame.as_of > q.opened || forecast.frame.recorded_at > forecast.committed_at {
        return refuse("the forecast's frame sees past its stimulus or its commit".into());
    }
    if forecast.frame.setup.template != q.template {
        return refuse("the forecast's set-up key is for another question".into());
    }
    let Some(observer) = observers(q) else {
        return refuse(format!(
            "nothing can settle {}, so it cannot be forecast",
            q.template
        ));
    };
    if forecast.origin != Origin::Backtest {
        let rows = store.read(
            LogId::Observed,
            &Cut {
                recorded_at: forecast.committed_at,
            },
        )?;
        let log = settle_log(&rows, q, forecast.committed_at);
        if !matches!(observer.read(&log), Reading::NotYet) {
            return refuse(format!(
                "the answer to {} already exists; a forecast comes first",
                q.template
            ));
        }
    }
    store.append(
        LogId::Ledger,
        forecast.committed_at,
        &[Row::Forecast(forecast.clone())],
        None,
    )?;
    Ok(())
}

/// What a question's observer reads when settling: observed events up to the time of
/// reading, and how far the sources that could carry the answer have been read.
fn settle_log(observed: &Rows, question: &Question, now: Time) -> Log {
    let events: Vec<&Event> = observed
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::Event(e) if e.at <= now => Some(e),
            _ => None,
        })
        .collect();
    let marks = &observed.watermarks;
    let read_to = if question.carriers.is_empty() {
        marks.values().min().copied()
    } else {
        question
            .carriers
            .iter()
            .map(|s| marks.get(s).copied().unwrap_or(Time::EARLIEST))
            .min()
    };
    Log {
        events: engine::collapse(events),
        read_to: read_to.unwrap_or(Time::EARLIEST),
        now,
    }
}

/// What `settle` did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settled {
    pub resolved: usize,
    pub voided: usize,
    pub corrected: usize,
    pub scored: usize,
    /// Forecasts still without a resolution.
    pub open: usize,
}

/// **settle**: run each open question's observer over the observed log. It returns a
/// value, not yet or void. Silence counts only once every source that could carry the
/// answer is read past the due time. Then score against the baselines passed in. Late
/// evidence adds a correction row. Simulated and proposed events are never read.
pub fn settle(
    store: &dyn Store,
    as_of: Time,
    observers: &ObserverFor,
    baselines: &BaselinesFor,
) -> Result<Settled, KernelError> {
    let cut = Cut { recorded_at: as_of };
    let observed = store.read(LogId::Observed, &cut)?;
    let mut forecasts: Vec<Forecast> = Vec::new();
    let mut latest: BTreeMap<ForecastId, (String, Resolved)> = BTreeMap::new();
    for row in store.read(LogId::Ledger, &cut)?.rows {
        match row {
            Row::Forecast(f) => forecasts.push(f),
            Row::Resolution(r) => {
                latest.insert(r.forecast, (r.id, r.found));
            }
            Row::Correction(c) => {
                latest.insert(c.forecast, (c.id, c.found));
            }
            _ => {}
        }
    }
    forecasts.sort_by(|a, b| a.id.cmp(&b.id));

    let mut done = Settled::default();
    for f in &forecasts {
        let Some(observer) = observers(&f.question) else {
            return Err(KernelError::Invalid(format!(
                "nothing can settle forecast {}",
                f.id
            )));
        };
        let by = match &f.question.observer {
            Some(name) if f.question.settle.is_none() => SettledBy::Observer(name.clone()),
            _ => SettledBy::Rule,
        };
        let (found, cites) = match observer.read(&settle_log(&observed, &f.question, as_of)) {
            Reading::NotYet => {
                done.open += usize::from(!latest.contains_key(&f.id));
                continue;
            }
            Reading::Value { value, cites } => (Resolved::Value(value), cites),
            Reading::Void(reason) => (Resolved::Void(reason), Vec::new()),
        };
        let mut rows = Vec::new();
        let row_id = match latest.get(&f.id) {
            None => {
                let mut r = Resolution {
                    id: String::new(),
                    forecast: f.id.clone(),
                    found: found.clone(),
                    by,
                    cites,
                    as_of,
                    recorded_at: as_of,
                };
                r.id = ledger::digest(&r);
                let id = r.id.clone();
                match found {
                    Resolved::Value(_) => done.resolved += 1,
                    Resolved::Void(_) => done.voided += 1,
                }
                rows.push(Row::Resolution(r));
                id
            }
            // Only new evidence that changes the value corrects a row.
            Some((before, was)) if matches!(found, Resolved::Value(_)) && *was != found => {
                let mut c = Correction {
                    id: String::new(),
                    forecast: f.id.clone(),
                    replaces: before.clone(),
                    found: found.clone(),
                    by,
                    cites,
                    as_of,
                    recorded_at: as_of,
                };
                c.id = ledger::digest(&c);
                let id = c.id.clone();
                done.corrected += 1;
                rows.push(Row::Correction(c));
                id
            }
            Some(_) => continue,
        };
        if let Resolved::Value(value) = &found
            && let Some((rule, value_score)) = ledger::score(&f.distribution, value)
        {
            let against = baselines(f)
                .into_iter()
                .filter_map(|(name, d)| {
                    ledger::score(&d, value)
                        .filter(|(r, _)| *r == rule)
                        .map(|(_, s)| (name, s))
                })
                .collect();
            let mut s = Score {
                id: String::new(),
                forecast: f.id.clone(),
                of: row_id,
                rule,
                value: value_score,
                baselines: against,
                setup: f.frame.setup.digest(),
                recorded_at: as_of,
            };
            s.id = ledger::digest(&s);
            done.scored += 1;
            rows.push(Row::Score(s));
        }
        store.append(LogId::Ledger, as_of, &rows, None)?;
    }
    Ok(done)
}

/// The largest move in a belief's confidence that one new record allows.
pub const STEP: f64 = 0.10;

/// A proposed change to a belief: a next version, or a way back to an earlier one.
#[derive(Clone, Debug, PartialEq)]
pub enum Revision {
    /// The next version. Its `evidence` lists the new records it steps on.
    Step(Belief),
    /// Undo the versions after `to` by appending a copy of `to`. Needs no gate.
    RollBack { belief: BeliefId, to: u32 },
}

/// What `revise` did, one entry per revision.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Revised {
    pub applied: Vec<(BeliefId, u32)>,
    pub refused: Vec<(BeliefId, String)>,
}

/// **revise**: write new belief versions from scores, one bounded step per record, behind
/// a backtest gate on held-out forecasts, with a way back. A record moves a belief once,
/// so a rolled-back change needs new evidence.
pub fn revise(
    store: &dyn Store,
    now: Time,
    revisions: &[Revision],
    gate: &Gate,
) -> Result<Revised, KernelError> {
    let mut versions: BTreeMap<BeliefId, Vec<Belief>> = BTreeMap::new();
    for row in store.read(LogId::Beliefs, &Cut { recorded_at: now })?.rows {
        if let Row::Belief(b) = row {
            versions.entry(b.id.clone()).or_default().push(b);
        }
    }
    let mut done = Revised::default();
    for revision in revisions {
        let next = match revision {
            Revision::Step(next) => {
                let have = versions
                    .get(&next.id)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                match check_step(have, next) {
                    Err(why) => {
                        done.refused.push((next.id.clone(), why));
                        continue;
                    }
                    Ok(()) if !gate(revision) => {
                        done.refused
                            .push((next.id.clone(), "the backtest gate did not pass it".into()));
                        continue;
                    }
                    Ok(()) => next.clone(),
                }
            }
            Revision::RollBack { belief, to } => {
                let have = versions.get(belief).map(Vec::as_slice).unwrap_or_default();
                let (Some(current), Some(target)) =
                    (have.last(), have.iter().find(|b| b.version == *to))
                else {
                    done.refused.push((
                        belief.clone(),
                        format!("there is no version {to} to go back to"),
                    ));
                    continue;
                };
                if *to >= current.version {
                    done.refused.push((
                        belief.clone(),
                        format!("version {to} is not before the current one"),
                    ));
                    continue;
                }
                Belief {
                    version: current.version + 1,
                    evidence: Vec::new(),
                    rolls_back: Some(current.version),
                    ..target.clone()
                }
            }
        };
        let next = Belief {
            recorded_at: now,
            ..next
        };
        store.append(LogId::Beliefs, now, &[Row::Belief(next.clone())], None)?;
        done.applied.push((next.id.clone(), next.version));
        versions.entry(next.id.clone()).or_default().push(next);
    }
    Ok(done)
}

fn check_step(have: &[Belief], next: &Belief) -> Result<(), String> {
    if !(0.0..=1.0).contains(&next.confidence) {
        return Err("confidence is between 0 and 1".into());
    }
    let Some(current) = have.last() else {
        return if next.version == 1 {
            Ok(())
        } else {
            Err(format!("the first version is 1, not {}", next.version))
        };
    };
    if next.version != current.version + 1 {
        return Err(format!(
            "version {} does not follow version {}",
            next.version, current.version
        ));
    }
    if next.about != current.about || next.of != current.of {
        return Err("a new version is about the same thing as the last".into());
    }
    let spent: BTreeSet<_> = have.iter().flat_map(|b| &b.evidence).collect();
    if let Some(used) = next.evidence.iter().find(|e| spent.contains(e)) {
        return Err(format!("record {used} has already moved this belief"));
    }
    let fresh: BTreeSet<_> = next.evidence.iter().collect();
    if fresh.is_empty() {
        return Err("a new version needs new evidence".into());
    }
    let bound = STEP * fresh.len() as f64 + 1e-12;
    if (next.confidence - current.confidence).abs() > bound {
        return Err(format!("a step of more than {STEP} per new record"));
    }
    Ok(())
}

fn events_of(rows: Rows) -> Vec<Event> {
    rows.rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Event(e) => Some(e),
            _ => None,
        })
        .collect()
}
