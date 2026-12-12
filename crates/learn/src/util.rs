//! Small helpers the modules share: reading what settled from the ledger, Brier scores,
//! seeds and JSON columns.

use kernel::ledger::{Forecast, Resolved, Score};
use kernel::nouns::{Time, Value};
use kernel::questions::{AnswerShape, Distribution};
use scoring::ledger::Ledger;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{LearnError, Result};

/// A forecast whose current row, as it stood at a time, found a value; with the score of
/// that row when it has one.
pub(crate) struct Found<'l> {
    pub forecast: &'l Forecast,
    pub value: &'l Value,
    /// When that row was recorded: when the outcome was known.
    pub known: Time,
    pub score: Option<&'l Score>,
}

/// Settled inputs for the floating-point learning gates, in commit order.
/// Exact losses stay out of the sample, including its training and holdout split.
pub(crate) fn found(ledger: &Ledger, now: Time) -> Vec<Found<'_>> {
    ledger
        .forecasts()
        .iter()
        .filter(|f| f.question.answer.decimal_unit().is_none())
        .filter_map(|f| {
            let row = ledger.current_before(&f.id, Time(now.0 + 1))?;
            let Resolved::Value(value) = &row.found else {
                return None;
            };
            Some(Found {
                forecast: f,
                value,
                known: row.recorded_at,
                score: ledger.score_of(&row.id),
            })
        })
        .collect()
}

/// The first of two outcomes, for a yes-or-no question.
pub(crate) fn first_of_two(shape: &AnswerShape) -> Option<&str> {
    match shape {
        AnswerShape::Outcomes(names) if names.len() == 2 => Some(&names[0]),
        _ => None,
    }
}

/// The Brier score of a probability `p` for a yes-or-no question, scored over both
/// outcomes, as the ledger scores it.
pub(crate) fn brier01(p: f64, yes: bool) -> f64 {
    2.0 * (p - f64::from(u8::from(yes))).powi(2)
}

/// A distribution scored against what was found, on the rule its shape is ranked on.
pub(crate) fn score_of(d: &Distribution, value: &Value) -> Result<f64> {
    kernel::ledger::score(d, value)
        .and_then(|(_, s)| s.as_number())
        .ok_or_else(|| LearnError::Invalid(format!("{value} does not fit the forecast's shape")))
}

/// The first eight bytes of a digest, as a seed.
pub(crate) fn seed_of<T: Serialize>(value: &T) -> u64 {
    let hex = kernel::ledger::digest(value);
    u64::from_str_radix(&hex[..16], 16).unwrap_or(0)
}

pub(crate) fn to_json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("learn's rows serialize")
}

pub(crate) fn from_json<T: DeserializeOwned>(text: &str, what: &str) -> Result<T> {
    serde_json::from_str(text).map_err(|e| LearnError::Store(format!("{what}: {e}")))
}

pub(crate) fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        0.0
    } else {
        xs.iter().sum::<f64>() / xs.len() as f64
    }
}
