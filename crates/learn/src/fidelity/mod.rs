//! The fidelity gate (design §15 "The test the app runs first" and its decisions "Scope"
//! and "Who first"; §08 "What restarts a record"; package 3.5): the per-person fidelity
//! test of package 2.3, run by the app as a job. Its result decides what is shown about a
//! person, never what is built.
//!
//! - Set-ups. Behavioural predictions are made with a model and a prompt set, a
//!   [`Setup`]. Each change of either, a rollback included, is a new [`Activation`]. It
//!   closes every gate at once, and queues a fresh test for each person tested first
//!   ([`Fidelity::observe`]; Builds 1, 4).
//! - Who is tested: the [`WHO_FIRST`] people you exchange most messages with, each with
//!   [`MIN_REPLIES`] replies or more. Pending tests coalesce: one per person, for the
//!   latest activation only (Builds 1, 2).
//! - When a person's newest fifth may be read: the first check at once; after that, for
//!   each person across every set-up, [`COOLDOWN`] after the last read, and only if the
//!   new newest fifth starts after the last message checked before. This is decided on
//!   the dates alone, before any answer is loaded, and again at the job's next run, on an
//!   import or at the deadline (Build 8). Through the cooldown the split stays where the
//!   last read cut it ([`Fidelity::slices`]; Build 7).
//! - The claim. Each read is claimed in one transaction, with its time, its cut and the
//!   last message it covers, before the answers are loaded. Nothing refunds it: a failure,
//!   a restart or a set-up change while it runs leaves it spent. A batch passes the most
//!   recent earlier read among its people to the harness as `Run::last_checked`, and
//!   `None` only when each is a first check (Build 9).
//! - Results: per person, read and activation, with the gain over past frequency and its
//!   interval, the spread ratio and the swap results. Passed, failed and not tested yet
//!   stay distinct, and earlier results are kept as history. A result that completes after
//!   its activation was replaced is kept and marked obsolete (Builds 3, 4).
//! - The gate ([`Fidelity::decide`]). Open only on a completed pass for this person under
//!   the activation in effect, with 300 replies or more. Missing, failed, untested,
//!   pending and interrupted tests leave it closed. It is asked before sampling and again
//!   before anything is returned ([`Fidelity::sample`], [`Fidelity::release`]); a closed
//!   gate withholds the predictions from the payload itself ([`Behavioural`]). Timing and
//!   practice on your own draft are not behavioural predictions and are not gated here
//!   (Build 5).
//! - The job ([`job`]): registered on the scheduler, every 30 minutes after sync and
//!   settle. Each check is one run set on the job table, one seed per person checked
//!   (Builds 1, 6).
//!
//! What the job reads comes through [`Inputs`]: the dates of the settled messages you
//! sent each person, then, once a read is claimed, the cases with what came of them; each
//! card as it stood before the batch's earliest cut; the persona; and the set-up in
//! effect. Diagnostics on
//! the earlier slices can never open the gate: only a result of a claimed read of the
//! newest fifth can, and no prompt is chosen here.

mod check;
mod gate;
pub mod job;
mod setup;
mod tables;

use std::collections::BTreeMap;

use evals::split::{CHECK_EVERY, Dated};
use kernel::nouns::{EntityId, Span, Time};
use serde::{Deserialize, Serialize};
use store::Db;
use store::rusqlite::{self, OptionalExtension, Row, params};

pub use evals::fidelity::{Case, MIN_REPLIES, Outcome};
pub use evals::persona::{Card, Persona};
pub use gate::{Behavioural, Gate, Pass};

use crate::Result;
use crate::util::from_json;

/// How many people are tested first: those you exchange most messages with.
pub const WHO_FIRST: usize = 5;
/// How long after a read of a person's newest fifth, under any set-up, before the next.
pub const COOLDOWN: Span = CHECK_EVERY;

/// What behavioural predictions are made with: the model, and the prompt set.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Setup {
    pub model: String,
    pub prompts: String,
}

/// One time a set-up took effect. A set-up that comes back takes effect again, under a
/// new number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Activation {
    pub n: i64,
    pub setup: Setup,
    pub at: Time,
}

/// A settled message you sent to a person, by its dates alone: when you sent it, when
/// what came of it was known, and whether a reply came. Nothing else of the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dates {
    pub id: String,
    pub person: EntityId,
    pub at: Time,
    pub known_at: Time,
    pub replied: bool,
}

impl Dated for Dates {
    fn key(&self) -> &str {
        &self.id
    }
    fn at(&self) -> Time {
        self.at
    }
    fn known_at(&self) -> Time {
        self.known_at
    }
}

/// What the gate's job reads, through whatever the app wires. An error says what could
/// not be read and carries no text from your records.
pub trait Inputs {
    /// The set-up behavioural predictions are made with now; `None` when none is wired.
    fn setup(&self) -> Option<Setup>;
    /// The dates of every settled message you sent to anyone.
    fn dates(&self, now: Time) -> Result<Vec<Dates>, String>;
    /// The same messages as cases, with what came of each. Asked only after a read is
    /// claimed.
    fn cases(&self, now: Time) -> Result<Vec<Case>, String>;
    /// A person's card as it stood before `frame`: a version recorded before it, drawn
    /// from records that happened and were known before it. `None` if none can be had.
    fn card(&self, person: &EntityId, frame: Time) -> Result<Option<Card>, String>;
    /// The persona the set-up in effect asks.
    fn persona(&self) -> &dyn Persona;
    /// The outcomes of the delay question.
    fn delay_buckets(&self) -> Vec<String>;
    /// The seed persona replies and the gain's interval are drawn on.
    fn seed(&self) -> u64;
    /// Persona replies per message.
    fn samples(&self) -> usize {
        evals::fidelity::SAMPLES
    }
}

impl<T: Inputs + ?Sized> Inputs for &T {
    fn setup(&self) -> Option<Setup> {
        (**self).setup()
    }
    fn dates(&self, now: Time) -> Result<Vec<Dates>, String> {
        (**self).dates(now)
    }
    fn cases(&self, now: Time) -> Result<Vec<Case>, String> {
        (**self).cases(now)
    }
    fn card(&self, person: &EntityId, frame: Time) -> Result<Option<Card>, String> {
        (**self).card(person, frame)
    }
    fn persona(&self) -> &dyn Persona {
        (**self).persona()
    }
    fn delay_buckets(&self) -> Vec<String> {
        (**self).delay_buckets()
    }
    fn seed(&self) -> u64 {
        (**self).seed()
    }
    fn samples(&self) -> usize {
        (**self).samples()
    }
}

/// A person's verdict under one set-up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Behavioural predictions may be shown.
    Passed,
    /// They may not: the pass rule was not met.
    Failed,
    /// No completed check: shown the same way as a fail.
    NotTestedYet,
    /// The read was claimed and the check did not finish. The read is spent. Only a
    /// result says this: the person is not tested yet.
    Interrupted,
}

impl Verdict {
    fn as_str(self) -> &'static str {
        match self {
            Verdict::Passed => "passed",
            Verdict::Failed => "failed",
            Verdict::NotTestedYet => "not_tested_yet",
            Verdict::Interrupted => "interrupted",
        }
    }

    fn parse(text: &str) -> rusqlite::Result<Verdict> {
        Ok(match text {
            "passed" => Verdict::Passed,
            "failed" => Verdict::Failed,
            "not_tested_yet" => Verdict::NotTestedYet,
            "interrupted" => Verdict::Interrupted,
            other => {
                return Err(rusqlite::Error::InvalidColumnType(
                    0,
                    format!("verdict {other}"),
                    rusqlite::types::Type::Text,
                ));
            }
        })
    }
}

/// Why a person is not tested, or not tested again, yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "waiting", rename_all = "snake_case")]
pub enum Waiting {
    /// No set-up is wired, so no prediction is made with one.
    NoSetup,
    /// Not among the people you exchange most messages with.
    NotAmongFirst,
    /// Too few replies to test: more history is needed.
    MoreHistory { replies: usize, need: usize },
    /// Queued, and not yet looked at by the job.
    Queued { activation: i64 },
    /// The newest fifth was read less than a month ago, under some set-up.
    Cooldown { activation: i64, next: Time },
    /// The newest fifth would start at or before the last message checked: more history
    /// after that date is needed.
    FreshCases { activation: i64, after: Time },
    /// No card could be built as of the cut, or the card holds a record past it.
    NoCard { activation: i64 },
    /// A read was claimed and the check is running.
    Checking { activation: i64, read: i64 },
}

impl Waiting {
    /// The next date the person may be checked, when a date is what they wait for.
    pub fn next(&self) -> Option<Time> {
        match self {
            Waiting::Cooldown { next, .. } => Some(*next),
            _ => None,
        }
    }

    /// In a sentence, for a screen or a command.
    pub fn say(&self) -> String {
        match self {
            Waiting::NoSetup => "no model and prompt set are wired yet".into(),
            Waiting::NotAmongFirst => "not among the people you exchange most messages with".into(),
            Waiting::MoreHistory { replies, need } => {
                format!("needs more history: {replies} of {need} replies")
            }
            Waiting::Queued { .. } => "queued".into(),
            Waiting::Cooldown { next, .. } => {
                format!("the newest fifth was read within the month; next check from {next}")
            }
            Waiting::FreshCases { after, .. } => format!(
                "needs more history: the next check needs a newest fifth that starts after \
                 {after}"
            ),
            Waiting::NoCard { .. } => "no card can be built as of the cut".into(),
            Waiting::Checking { .. } => "being checked now".into(),
        }
    }
}

/// One read of a person's newest fifth, as claimed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Read {
    pub n: i64,
    pub person: EntityId,
    /// The activation it was claimed for.
    pub activation: i64,
    /// Its batch: the run set `fidelity-<batch>` on the job table.
    pub batch: i64,
    pub seed: u32,
    /// When it was claimed.
    pub at: Time,
    /// The cut between the oldest 60% and the next 20%, frozen for the cooldown.
    pub accept_from: Time,
    /// The first message of the newest fifth.
    pub check_from: Time,
    /// The last message in it.
    pub last_stimulus: Time,
    /// Settled messages the split held.
    pub cases: usize,
    /// What the batch passed as `Run::last_checked`.
    pub last_checked: Option<Time>,
}

/// The numbers behind a verdict, as package 2.3 returns them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Numbers {
    pub check_from: Time,
    /// Messages predicted: the newest fifth.
    pub cases: usize,
    pub accuracy: f64,
    pub baseline_accuracy: f64,
    /// Accuracy over the past-frequency baseline's, with its interval.
    pub gain: Gain,
    pub spread: Spread,
    /// The persona-swap check: each other card's score on this person's replies.
    pub swaps: Vec<Swap>,
    pub silence: Scores,
    pub delay: Scores,
    pub stance: Scores,
    /// Persona calls that failed.
    pub failed: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gain {
    pub low: f64,
    pub estimate: f64,
    pub high: f64,
    pub level: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spread {
    pub real: f64,
    pub simulated: f64,
    /// Simulated over real.
    pub ratio: f64,
    /// At least 70% of the real spread.
    pub holds: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Swap {
    pub card_of: EntityId,
    pub own: f64,
    pub swapped: f64,
    /// The other card scored worse.
    pub worse: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scores {
    pub forecasts: usize,
    pub model: f64,
    pub baselines: BTreeMap<String, f64>,
    pub beats_baselines: bool,
}

/// What one read found.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Recorded {
    pub read: i64,
    pub person: EntityId,
    pub activation: i64,
    pub setup: Setup,
    pub verdict: Verdict,
    /// It completed after its activation was replaced: kept, and ignored by the gate.
    pub obsolete: bool,
    pub replies: usize,
    /// The parts of the pass rule a fail fell short on: `gain`, `gain_interval`,
    /// `spread`, `swap:<person>`, `no_card_to_swap`.
    pub shortfalls: Vec<String>,
    pub numbers: Option<Numbers>,
    /// Why a check did not finish.
    pub why: Option<String>,
    pub at: Time,
}

/// A test queued for a person.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Pending {
    pub person: EntityId,
    pub activation: i64,
    pub waiting: Waiting,
    pub queued_at: Time,
}

/// What is known of one person under the set-up in effect.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Status {
    pub person: EntityId,
    /// Messages exchanged with you, and replies from them, as the job last read them.
    pub messages: usize,
    pub replies: usize,
    /// Their place among the people tested first.
    pub rank: Option<usize>,
    /// The activation in effect.
    pub activation: Option<i64>,
    /// Passed, failed or not tested yet, under the activation in effect.
    pub verdict: Verdict,
    /// The result behind a passed or failed verdict.
    pub result: Option<Recorded>,
    /// Why they are not tested, or not tested again, yet.
    pub waiting: Option<Waiting>,
    /// The next date they may be checked, when a date is what they wait for.
    pub next: Option<Time>,
    /// Every result, newest first, under any set-up.
    pub history: Vec<Recorded>,
}

/// Where a person's history is cut for anything that tunes or compares: the oldest 60%
/// before `tune_before`, the next 20% before `compare_before`. Through the cooldown these
/// are the cuts of the last read, so an import cannot move the cases read into them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Slices {
    pub tune_before: Time,
    pub compare_before: Time,
    /// The end of the cooldown, while the cuts are frozen.
    pub frozen_until: Option<Time>,
}

/// What one run of the job did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Ticked {
    /// The activation in effect.
    pub activation: Option<i64>,
    /// The reads this run claimed.
    pub claimed: Vec<Read>,
    /// What they found.
    pub recorded: Vec<Recorded>,
}

/// The gate over one data folder.
pub struct Fidelity<'a> {
    pub(crate) db: &'a Db,
}

impl<'a> Fidelity<'a> {
    /// The gate over a data folder. Makes its tables if the folder lacks them.
    pub fn open(db: &'a Db) -> Result<Fidelity<'a>> {
        tables::make(db)?;
        Ok(Fidelity { db })
    }

    /// Every read, in the order claimed.
    pub fn reads(&self) -> Result<Vec<Read>> {
        Ok(self.db.read_sql(|c| {
            let mut q = c.prepare(&format!("SELECT {READ} FROM fidelity_reads ORDER BY n"))?;
            let rows = q.query_map([], read_row)?;
            rows.collect()
        })?)
    }

    /// The last read of a person's newest fifth, under any set-up.
    pub(crate) fn last_read(&self, person: &EntityId) -> Result<Option<Read>> {
        Ok(self.db.read_sql(|c| last_read(c, person))?)
    }

    /// Every result for a person, newest first.
    pub fn results(&self, person: &EntityId) -> Result<Vec<Recorded>> {
        let rows: Vec<RecordedRow> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT r.read, r.person, r.activation, a.model, a.prompts, r.verdict, r.obsolete,
                        r.replies, r.shortfalls, r.numbers, r.why, r.at
                 FROM fidelity_results r JOIN fidelity_activations a ON a.n = r.activation
                 WHERE r.person = ?1 ORDER BY r.read DESC",
            )?;
            let rows = q.query_map([person.as_str()], |r| {
                Ok(RecordedRow {
                    read: r.get(0)?,
                    person: r.get(1)?,
                    activation: r.get(2)?,
                    setup: Setup {
                        model: r.get(3)?,
                        prompts: r.get(4)?,
                    },
                    verdict: Verdict::parse(&r.get::<_, String>(5)?)?,
                    obsolete: r.get::<_, i64>(6)? == 1,
                    replies: count(r, 7)?,
                    shortfalls: r.get(8)?,
                    numbers: r.get(9)?,
                    why: r.get(10)?,
                    at: r.get(11)?,
                })
            })?;
            rows.collect()
        })?;
        rows.into_iter().map(RecordedRow::into_recorded).collect()
    }

    /// Every test queued and not yet claimed, by person.
    pub fn pending(&self) -> Result<Vec<Pending>> {
        let rows: Vec<(String, i64, Option<String>, i64)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT person, activation, waiting, queued_at FROM fidelity_jobs
                 WHERE state = 'pending' ORDER BY person",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            rows.collect()
        })?;
        rows.into_iter()
            .map(|(person, activation, waiting, at)| {
                Ok(Pending {
                    person: EntityId::new(person),
                    activation,
                    waiting: match waiting {
                        Some(w) => from_json(&w, "a pending test's wait")?,
                        None => Waiting::Queued { activation },
                    },
                    queued_at: Time(at),
                })
            })
            .collect()
    }

    /// Where a person's history is cut for tuning and comparing (Build 7): frozen at the
    /// last read's cuts through its cooldown, otherwise where `dates` cut it now. `None`
    /// when the dates are too few to cut.
    pub fn slices(&self, person: &EntityId, dates: &[Dates], now: Time) -> Result<Option<Slices>> {
        if let Some(last) = self.last_read(person)? {
            let until = last.at.plus(COOLDOWN);
            if now < until {
                return Ok(Some(Slices {
                    tune_before: last.accept_from,
                    compare_before: last.check_from,
                    frozen_until: Some(until),
                }));
            }
        }
        let mine: Vec<&Dates> = dates.iter().filter(|d| d.person == *person).collect();
        Ok(evals::split::Split::new(mine).ok().map(|s| Slices {
            tune_before: s.accept_from(),
            compare_before: s.check_from(),
            frozen_until: None,
        }))
    }
}

/// The columns of a read, in the order [`read_row`] takes them.
pub(crate) const READ: &str = "n, person, activation, batch, seed, at, accept_from, check_from, \
                               last_stimulus, cases, last_checked";

pub(crate) fn read_row(r: &Row) -> rusqlite::Result<Read> {
    Ok(Read {
        n: r.get(0)?,
        person: EntityId::new(r.get::<_, String>(1)?),
        activation: r.get(2)?,
        batch: r.get(3)?,
        seed: r.get(4)?,
        at: Time(r.get(5)?),
        accept_from: Time(r.get(6)?),
        check_from: Time(r.get(7)?),
        last_stimulus: Time(r.get(8)?),
        cases: count(r, 9)?,
        last_checked: r.get::<_, Option<i64>>(10)?.map(Time),
    })
}

/// A count stored as an integer.
pub(crate) fn count(r: &Row, i: usize) -> rusqlite::Result<usize> {
    Ok(r.get::<_, i64>(i)?.max(0) as usize)
}

pub(crate) fn last_read(
    c: &rusqlite::Connection,
    person: &EntityId,
) -> rusqlite::Result<Option<Read>> {
    c.query_row(
        &format!(
            "SELECT {READ} FROM fidelity_reads WHERE person = ?1 ORDER BY at DESC, n DESC LIMIT 1"
        ),
        params![person.as_str()],
        read_row,
    )
    .optional()
}

struct RecordedRow {
    read: i64,
    person: String,
    activation: i64,
    setup: Setup,
    verdict: Verdict,
    obsolete: bool,
    replies: usize,
    shortfalls: String,
    numbers: Option<String>,
    why: Option<String>,
    at: i64,
}

impl RecordedRow {
    fn into_recorded(self) -> Result<Recorded> {
        Ok(Recorded {
            read: self.read,
            person: EntityId::new(self.person),
            activation: self.activation,
            setup: self.setup,
            verdict: self.verdict,
            obsolete: self.obsolete,
            replies: self.replies,
            shortfalls: from_json(&self.shortfalls, "a result's shortfalls")?,
            numbers: match self.numbers {
                Some(n) => Some(from_json(&n, "a result's numbers")?),
                None => None,
            },
            why: self.why,
            at: Time(self.at),
        })
    }
}
