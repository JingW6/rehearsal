//! Calibration and the display threshold, kept per question template under its set-up
//! (§07 "Calibration"; §08 "Calibration").
//!
//! The calibration map is a sigmoid (Platt) map of the template's first outcome, fitted
//! on its live scored forecasts once 50 are scored, and refit at the start of each week
//! (Monday 00:00 UTC). Before that, none. The map is applied before the forecast is
//! committed, so the probability committed is the one displayed. The ledger keeps only
//! the committed probability: the raw one a map was fitted on is read back through the
//! map that was in force when that forecast was committed, so the maps follow from the
//! ledger alone.
//!
//! The display threshold is the adaptive conformal threshold of package 1.1 over the
//! same template's live scored forecasts, as they stood when a forecast is committed. A
//! forecast at or under it is stored and scored, and marked as not shown.

use std::collections::{BTreeMap, BTreeSet};

use kernel::ledger::{Forecast, Resolved};
use kernel::nouns::{Time, Value};
use kernel::questions::{AnswerShape, Distribution};
use stats::calibrate::{CLIP, Platt};
use stats::conformal::{self, Adaptive, Coverage};
use stats::logistic::{logit, sigmoid};

use crate::ledger::{Ledger, binary, is_live};

/// Scored forecasts before a calibration map is fitted.
pub const AFTER: usize = 50;

/// The start of the week `t` falls in: Monday 00:00 UTC.
pub fn week_of(t: Time) -> Time {
    let days = t.0.div_euclid(86_400);
    // 1970-01-01 was a Thursday: three days after a Monday.
    Time((days - (days + 3).rem_euclid(7)) * 86_400)
}

/// The map in force for one set-up during one week.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calibration {
    pub map: Platt,
    /// The week it was fitted at.
    pub week: Time,
    /// The scored forecasts it was fitted on.
    pub fitted_on: usize,
}

/// The calibration map in force for a forecast of set-up `setup` committed at `at`, or
/// none before 50 of its live forecasts are scored. Only templates with two outcomes
/// are calibrated.
pub fn calibration(ledger: &Ledger, setup: &str, at: Time) -> Option<Calibration> {
    let target = week_of(at);
    let ours: Vec<(&Forecast, &str, f64)> = ledger
        .forecasts()
        .iter()
        .filter(|f| is_live(f) && f.committed_at < target && f.frame.setup.digest() == setup)
        .filter_map(|f| binary(f).map(|(first, p)| (f, first, p)))
        .collect();
    // Week by week: the map of a week is fitted on raw probabilities, read back through
    // the map in force when each forecast was committed, in an earlier week.
    let mut weeks: BTreeSet<Time> = ours.iter().map(|(f, ..)| week_of(f.committed_at)).collect();
    weeks.insert(target);
    let mut maps: BTreeMap<Time, Option<Calibration>> = BTreeMap::new();
    for week in weeks {
        let (mut ps, mut ys) = (Vec::new(), Vec::new());
        for (f, first, p) in &ours {
            let Some(row) = ledger.current_before(&f.id, week) else {
                continue;
            };
            let Resolved::Value(value) = &row.found else {
                continue;
            };
            if ledger.score_of(&row.id).is_none() {
                continue;
            }
            let raw = match maps.get(&week_of(f.committed_at)) {
                Some(Some(c)) => match raw_of(&c.map, *p) {
                    Some(raw) => raw,
                    None => continue,
                },
                _ => *p,
            };
            ps.push(raw);
            ys.push(value.as_text() == Some(*first));
        }
        let fitted = (ps.len() >= AFTER)
            .then(|| Platt::fit(&ps, &ys).ok())
            .flatten()
            .map(|map| Calibration {
                map,
                week,
                fitted_on: ps.len(),
            });
        maps.insert(week, fitted);
    }
    maps.remove(&target).flatten()
}

/// The raw probability a map took to `p`, or none when the map is flat.
fn raw_of(map: &Platt, p: f64) -> Option<f64> {
    if map.a.abs() < 1e-9 {
        return None;
    }
    let z = logit(p.clamp(CLIP, 1.0 - CLIP));
    Some(sigmoid((z - map.b) / map.a))
}

/// A distribution through a calibration map: the first outcome's probability is mapped
/// and the other takes the rest.
pub fn apply(c: &Calibration, d: &Distribution, shape: &AnswerShape) -> Distribution {
    match (shape, d) {
        (AnswerShape::Outcomes(names), Distribution::Outcomes(p)) if names.len() == 2 => {
            let Some(&first) = p.get(&names[0]) else {
                return d.clone();
            };
            let mapped = c.map.map(first);
            Distribution::Outcomes(BTreeMap::from([
                (names[0].clone(), mapped),
                (names[1].clone(), 1.0 - mapped),
            ]))
        }
        _ => d.clone(),
    }
}

/// The display threshold in force for a forecast of set-up `setup` committed at `at`:
/// adaptive conformal coverage over its live forecasts scored before then, in the order
/// they were settled.
pub fn display(ledger: &Ledger, setup: &str, at: Time) -> Coverage {
    let mut settled: Vec<(Time, usize, f64)> = ledger
        .forecasts()
        .iter()
        .enumerate()
        .filter(|(_, f)| is_live(f) && f.committed_at < at && f.frame.setup.digest() == setup)
        .filter_map(|(i, f)| {
            let Distribution::Outcomes(p) = &f.distribution else {
                return None;
            };
            let row = ledger.current_before(&f.id, at)?;
            let Resolved::Value(Value::Text(outcome)) = &row.found else {
                return None;
            };
            // Revising the citation does not move a score to the end of the sequence.
            let at = ledger
                .score_of(&row.id)
                .map_or(row.recorded_at, |s| s.recorded_at);
            Some((at, i, conformal::score(p, outcome)))
        })
        .collect();
    settled.sort_by_key(|&(at, i, _)| (at, i));
    let scores: Vec<f64> = settled.into_iter().map(|(.., s)| s).collect();
    Adaptive::default().run(&scores)
}

/// A forecast is shown when its most likely outcome is over the threshold. A number has
/// no threshold yet, so it is not shown.
pub fn shows(coverage: &Coverage, d: &Distribution) -> bool {
    match d {
        Distribution::Outcomes(p) => p
            .values()
            .copied()
            .max_by(f64::total_cmp)
            .is_some_and(|top| coverage.shows(top)),
        Distribution::Quantiles { .. } | Distribution::Decimal { .. } => false,
    }
}
