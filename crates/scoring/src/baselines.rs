//! The three baselines per question template (§08 "Baselines"): the global base rate,
//! the entity's own past frequency, and its last outcome carried forward. Each is a
//! distribution in the forecast's answer shape, scored by the kernel on the same
//! forecast, so "beats its baselines" means all three, on the same forecasts.
//!
//! A baseline reads only past questions of the same template whose window closed before
//! the forecast's stimulus, as their ledger rows stood before the forecast was committed.
//! It sees nothing the forecast could not have seen.
//!
//! For named outcomes: the global base rate and the past frequency count each outcome
//! once more than it happened (Laplace), so with no history they are even; the last
//! outcome is all on what happened last, or even when nothing has. For a number: the
//! quantiles of past values at the forecast's levels, and the last value at every level;
//! a baseline with no past value is left out.

use std::collections::BTreeMap;

use kernel::decimal::Decimal;
use kernel::ledger::{Forecast, Resolved};
use kernel::nouns::{EntityId, Time, Value};
use kernel::questions::{AnswerShape, Distribution, Quantile, quantile};

use crate::ledger::{GLOBAL_BASE_RATE, LAST_OUTCOME, Ledger, PAST_FREQUENCY};

/// The three baselines of `forecast`, named as in [`crate::ledger::BASELINES`].
pub fn three(ledger: &Ledger, forecast: &Forecast) -> Vec<(String, Distribution)> {
    let q = &forecast.question;
    // Each past question once, by subject and opening, with its value as it stood.
    let mut past: BTreeMap<(Time, EntityId), &Value> = BTreeMap::new();
    for g in ledger.forecasts() {
        let p = &g.question;
        if p.template != q.template || p.due >= q.opened || p.answer != q.answer {
            continue;
        }
        if let Some(s) = ledger.current_before(&g.id, forecast.committed_at)
            && let Resolved::Value(v) = &s.found
        {
            past.entry((p.opened, p.subject.clone())).or_insert(v);
        }
    }
    let all: Vec<&Value> = past.values().copied().collect();
    let own: Vec<&Value> = past
        .iter()
        .filter(|((_, who), _)| *who == q.subject)
        .map(|(_, v)| *v)
        .collect();
    let last = own.last().copied();

    let mut out = Vec::new();
    match (&q.answer, &forecast.distribution) {
        (AnswerShape::Outcomes(names), _) => {
            out.push((GLOBAL_BASE_RATE.to_owned(), frequency(names, &all)));
            out.push((PAST_FREQUENCY.to_owned(), frequency(names, &own)));
            let carried = last
                .and_then(Value::as_text)
                .filter(|v| names.iter().any(|n| n == v));
            let last = match carried {
                Some(v) => names
                    .iter()
                    .map(|n| (n.clone(), f64::from(u8::from(n == v))))
                    .collect(),
                None => even(names),
            };
            out.push((LAST_OUTCOME.to_owned(), Distribution::Outcomes(last)));
        }
        (AnswerShape::Number { unit }, Distribution::Quantiles { points, .. }) => {
            let levels: Vec<f64> = points.iter().map(|p| p.level).collect();
            let at = |value: &dyn Fn(f64) -> f64| Distribution::Quantiles {
                unit: unit.clone(),
                points: levels
                    .iter()
                    .map(|&level| Quantile {
                        level,
                        value: value(level),
                    })
                    .collect(),
            };
            for (name, values) in [(GLOBAL_BASE_RATE, &all), (PAST_FREQUENCY, &own)] {
                let mut xs: Vec<f64> = values.iter().filter_map(|v| v.as_number()).collect();
                if xs.is_empty() {
                    continue;
                }
                xs.sort_by(f64::total_cmp);
                out.push((name.to_owned(), at(&|level| quantile(&xs, level))));
            }
            if let Some(x) = last.and_then(Value::as_number) {
                out.push((LAST_OUTCOME.to_owned(), at(&|_| x)));
            }
        }
        (AnswerShape::Number { .. }, Distribution::Decimal { unit, .. }) => {
            for (name, values) in [(GLOBAL_BASE_RATE, &all), (PAST_FREQUENCY, &own)] {
                let xs: Vec<_> = values
                    .iter()
                    .filter_map(|v| match v {
                        Value::Decimal(d) if d.unit == *unit => Some(&d.amount),
                        _ => None,
                    })
                    .collect();
                if let Some(points) = Decimal::quantiles(xs) {
                    out.push((
                        name.into(),
                        Distribution::Decimal {
                            unit: unit.clone(),
                            points: Box::new(points),
                        },
                    ));
                }
            }
            if let Some(Value::Decimal(d)) = last
                && d.unit == *unit
            {
                out.push((
                    LAST_OUTCOME.into(),
                    Distribution::Decimal {
                        unit: unit.clone(),
                        points: Box::new(std::array::from_fn(|_| d.amount.clone())),
                    },
                ));
            }
        }
        (AnswerShape::Number { .. }, Distribution::Outcomes(_)) => {}
    }
    out
}

fn even(names: &[String]) -> BTreeMap<String, f64> {
    let share = 1.0 / names.len().max(1) as f64;
    names.iter().map(|n| (n.clone(), share)).collect()
}

/// Each outcome's share, counting each once more than it happened.
fn frequency(names: &[String], values: &[&Value]) -> Distribution {
    let counts: Vec<f64> = names
        .iter()
        .map(|n| values.iter().filter(|v| v.as_text() == Some(n)).count() as f64 + 1.0)
        .collect();
    let total: f64 = counts.iter().sum();
    Distribution::Outcomes(
        names
            .iter()
            .zip(counts)
            .map(|(n, c)| (n.clone(), c / total))
            .collect(),
    )
}
