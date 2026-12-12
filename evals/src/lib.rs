//! The test the app runs first (design §15 "The test the app runs first"; §08 "Prompt
//! and schema changes"; package 2.3). It gates what is shown, not what is built.
//!
//! - [`split`]: the date split. The oldest 60% of settled forecasts tune, the next 20%
//!   accept, and the newest 20% are checked at most once a month. A training side holds
//!   only what was known before its cut, including the versions of the cards and
//!   the records used to build them.
//! - [`fidelity`]: the per-person fidelity test. For each person with 300 replies or
//!   more, fit the [`timing`] layer on the first 80% of their history, predict the last
//!   20% (silence, delay bucket, and stance out of five through the [`persona`]), score
//!   each against the three baselines, run the variance check and the persona-swap
//!   check, and judge the pass rule.
//!
//! The harness holds code, never data: it reads what it is handed and returns its
//! result, and writes nothing. Persona replies go through the gateway, so a backtest
//! replays from its cache and is charged to its budget.

#![forbid(unsafe_code)]

use std::fmt;

use kernel::nouns::Time;

pub mod fidelity;
pub mod persona;
pub mod split;
pub mod timing;

/// Why the harness would not run. Nothing was asked of a model.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// Too few settled items, or too few dates, to cut into three non-empty sides.
    TooFew { settled: usize },
    /// The newest 20% was read less than a month ago.
    CheckedRecently { last: Time, next: Time },
    /// A record on the training side is dated at or after the cut.
    Leak { record: String, at: Time, cut: Time },
    /// A source record or derived card version was first available at or after the cut.
    Unavailable {
        item: String,
        recorded_at: Time,
        cut: Time,
    },
    /// An input the harness cannot read: a stance outside 1 to 5, a delay bucket the
    /// question does not name, two cards for one person.
    Invalid(String),
    /// The persona could not be asked: the gateway refused, such as for budget.
    Persona(String),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::TooFew { settled } => write!(
                f,
                "{settled} settled items cannot be cut by date into a side to tune, one to \
                 accept and one to check"
            ),
            Refused::CheckedRecently { last, next } => write!(
                f,
                "the newest 20% was checked at {last}; it may be checked again from {next}"
            ),
            Refused::Leak { record, at, cut } => write!(
                f,
                "record {record}, dated {at}, is on the training side of a split cut at {cut}"
            ),
            Refused::Unavailable {
                item,
                recorded_at,
                cut,
            } => write!(
                f,
                "{item} was first available at {recorded_at}, too late for the split at {cut}"
            ),
            Refused::Invalid(why) => f.write_str(why),
            Refused::Persona(why) => write!(f, "the persona could not be asked: {why}"),
        }
    }
}

impl std::error::Error for Refused {}
