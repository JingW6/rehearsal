//! Selection and tier badges 3 and 4 (§03 "What a pack is", "Extension points:
//! Selection policy"; §08 "Candidates per variable").
//!
//! Several behaviours may be scored for one governed thing; exactly one is active. The
//! best score on the same questions wins, and the simpler behaviour wins a tie. With no
//! question scored under every candidate, the one active stays, or the simplest is.
//! Promotion and demotion rules are package 3.2's; this is the mechanism they use.
//!
//! A badge belongs to one question template under one set-up. Tier 3, scored: it beats
//! its three baselines here over 30 or more live settled forecasts. Tier 4, calibrated:
//! also, over 50 or more, its 80% ranges hold between 70% and 90% of the time.

use std::collections::BTreeMap;

use kernel::ledger::Score;
use kernel::nouns::{BehaviourId, EntityId, KindId, QuestionTemplateId, Time, Value};
use kernel::questions::Distribution;
use kernel::schema::{BehaviourDef, Grounding, Schema, Target};

use crate::ledger::{BASELINES, Ledger, is_live};

/// Live settled forecasts before tier 3.
pub const SCORED_AFTER: usize = 30;
/// Live settled forecasts before tier 4.
pub const CALIBRATED_AFTER: usize = 50;
/// The range tier 4 checks, and the share of the time it must hold.
pub const RANGE: f64 = 0.8;
pub const HOLDS_LOW: f64 = 0.70;
pub const HOLDS_HIGH: f64 = 0.90;

/// The tiers earned on your machine. Tiers 1 and 2 are the kernel's pack checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// Tier 3: beats its baselines here.
    Scored = 3,
    /// Tier 4: and its ranges hold.
    Calibrated = 4,
}

/// Simpler first. A tie goes to the simpler behaviour.
pub fn simplicity(g: Grounding) -> u8 {
    match g {
        Grounding::Observed => 0,
        Grounding::Rule => 1,
        Grounding::Assumed => 2,
        Grounding::Fitted => 3,
        Grounding::Voice => 4,
    }
}

/// Which behaviour is active for each governed thing of each kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub active: BTreeMap<(KindId, Target), BehaviourId>,
}

/// A question, the same under every set-up: its template, subject and opening.
type QuestionKey = (QuestionTemplateId, EntityId, Time);

/// The mean score of each question scored under a set-up that holds `behaviour`.
fn scores_under(ledger: &Ledger, behaviour: &BehaviourId) -> BTreeMap<QuestionKey, f64> {
    let mut sums: BTreeMap<QuestionKey, (f64, usize)> = BTreeMap::new();
    for f in ledger.forecasts() {
        if !f
            .frame
            .setup
            .behaviours
            .iter()
            .any(|b| b.behaviour == *behaviour)
        {
            continue;
        }
        let Some((_, _, Some(score))) = ledger.valued(&f.id) else {
            continue;
        };
        let q = &f.question;
        let sum = sums
            .entry((q.template.clone(), q.subject.clone(), q.opened))
            .or_default();
        sum.0 += score.value;
        sum.1 += 1;
    }
    sums.into_iter()
        .map(|(k, (sum, n))| (k, sum / n as f64))
        .collect()
}

/// Choose one active behaviour for each governed thing from the ledger's scores.
pub fn select(schema: &Schema, ledger: &Ledger) -> Selection {
    let mut groups: BTreeMap<(KindId, Target), Vec<&BehaviourDef>> = BTreeMap::new();
    for b in schema.behaviours.values() {
        groups
            .entry((b.kind.clone(), b.governs.clone()))
            .or_default()
            .push(b);
    }
    let simpler = |b: &BehaviourDef| (simplicity(b.grounding), b.behaviour.clone());
    let mut active = BTreeMap::new();
    for (governed, candidates) in groups {
        let scored: Vec<BTreeMap<QuestionKey, f64>> = candidates
            .iter()
            .map(|b| scores_under(ledger, &b.behaviour))
            .collect();
        let shared: Vec<&QuestionKey> = scored[0]
            .keys()
            .filter(|k| scored.iter().all(|s| s.contains_key(*k)))
            .collect();
        let chosen = if candidates.len() > 1 && !shared.is_empty() {
            let mean = |s: &BTreeMap<QuestionKey, f64>| {
                shared.iter().map(|k| s[*k]).sum::<f64>() / shared.len() as f64
            };
            candidates
                .iter()
                .zip(&scored)
                .min_by(|(a, sa), (b, sb)| {
                    mean(sa)
                        .total_cmp(&mean(sb))
                        .then_with(|| simpler(a).cmp(&simpler(b)))
                })
                .map(|(b, _)| *b)
        } else {
            let all = candidates.iter().copied();
            all.clone()
                .filter(|b| b.active)
                .min_by_key(|b| simpler(b))
                .or_else(|| all.min_by_key(|b| simpler(b)))
        };
        if let Some(b) = chosen {
            active.insert(governed, b.behaviour.clone());
        }
    }
    Selection { active }
}

impl Selection {
    /// The schema with exactly the selected behaviours active.
    pub fn apply(&self, schema: &Schema) -> Schema {
        let mut out = schema.clone();
        for b in out.behaviours.values_mut() {
            if let Some(chosen) = self.active.get(&(b.kind.clone(), b.governs.clone())) {
                b.active = *chosen == b.behaviour;
            }
        }
        out
    }
}

/// The set of outcomes a forecast gives at least 80% to, most likely first, or its
/// range from the 10th to the 90th percentile; and whether `value` fell in it.
fn in_range(d: &Distribution, value: &Value) -> Option<bool> {
    match (d, value) {
        (Distribution::Outcomes(p), Value::Text(v)) => {
            let mut sorted: Vec<(&String, f64)> = p.iter().map(|(k, v)| (k, *v)).collect();
            sorted.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
            let mut total = 0.0;
            for (name, share) in sorted {
                if total >= RANGE - 1e-9 {
                    break;
                }
                if name == v {
                    return Some(true);
                }
                total += share;
            }
            Some(false)
        }
        (Distribution::Quantiles { points, .. }, Value::Number(y)) => {
            let low = (1.0 - RANGE) / 2.0;
            let near = |level: f64| {
                points
                    .iter()
                    .min_by(|a, b| (a.level - level).abs().total_cmp(&(b.level - level).abs()))
                    .map(|q| q.value)
            };
            Some(near(low)? <= *y && *y <= near(1.0 - low)?)
        }
        _ => None,
    }
}

/// The badge one set-up has earned here, from its live scored forecasts.
pub fn badge(ledger: &Ledger, setup: &str) -> Option<Tier> {
    let settled: Vec<(&Distribution, &Value, &Score)> = ledger
        .forecasts()
        .iter()
        .filter(|f| is_live(f) && f.frame.setup.digest() == setup)
        .filter_map(|f| {
            let (_, value, score) = ledger.valued(&f.id)?;
            let score = score.filter(|s| BASELINES.iter().all(|b| s.baselines.contains_key(*b)))?;
            Some((&f.distribution, value, score))
        })
        .collect();
    let n = settled.len();
    if n < SCORED_AFTER {
        return None;
    }
    let mean =
        |x: &dyn Fn(&Score) -> f64| settled.iter().map(|(_, _, s)| x(s)).sum::<f64>() / n as f64;
    let score = mean(&|s| s.value);
    if !BASELINES.iter().all(|b| score < mean(&|s| s.baselines[*b])) {
        return None;
    }
    if n < CALIBRATED_AFTER {
        return Some(Tier::Scored);
    }
    let held = settled
        .iter()
        .filter(|(d, v, _)| in_range(d, v) == Some(true))
        .count() as f64
        / n as f64;
    Some(if (HOLDS_LOW..=HOLDS_HIGH).contains(&held) {
        Tier::Calibrated
    } else {
        Tier::Scored
    })
}
