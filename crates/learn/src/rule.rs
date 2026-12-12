//! Rules (Build 11; design §04 "From assumed to scored", row "Rule"): a behaviour computed
//! from stated rules is never promoted or demoted. When its output stops matching the
//! records, such as a balance that does not reconcile, it is flagged, and it stays a rule.
//!
//! A rule's forecast states what the rule computes. It matches when what was found is the
//! outcome it gave the most to, or, for a number, lies inside the range of its quantiles.
//! Each forecast that does not match flags the rule once.

use kernel::nouns::{BehaviourId, EntityId, ForecastId, Time, Value};
use kernel::questions::Distribution;
use kernel::schema::Grounding;
use scoring::ledger::Ledger;
use store::rusqlite::params;

use crate::util::found;
use crate::{Learn, Result};

/// A rule whose output did not match the records.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleFlag {
    pub rule: BehaviourId,
    pub entity: EntityId,
    pub forecast: ForecastId,
    pub why: String,
    pub at: Time,
}

/// Why what was found does not match what a rule computed, if it does not.
fn mismatch(d: &Distribution, v: &Value) -> Option<String> {
    match (d, v) {
        (Distribution::Outcomes(p), Value::Text(o)) => {
            let given = p.get(o).copied().unwrap_or(0.0);
            let top = p.values().copied().fold(0.0, f64::max);
            (given < top).then(|| format!("the rule computed another outcome than {o}"))
        }
        (Distribution::Quantiles { points, .. }, Value::Number(y)) => {
            let low = points.iter().map(|q| q.value).fold(f64::INFINITY, f64::min);
            let high = points
                .iter()
                .map(|q| q.value)
                .fold(f64::NEG_INFINITY, f64::max);
            let tolerance = 1e-9 * y.abs().max(1.0);
            (*y < low - tolerance || *y > high + tolerance)
                .then(|| format!("the records show {y}; the rule computed {low} to {high}"))
        }
        _ => Some(format!(
            "the records show {v}, which the rule's output cannot hold"
        )),
    }
}

impl Learn<'_> {
    /// Check every settled forecast made under a rule against what the records showed,
    /// and flag each rule whose output did not match. Returns the flags raised now.
    pub fn check_rules(&self, ledger: &Ledger, now: Time) -> Result<Vec<RuleFlag>> {
        let mut raised = Vec::new();
        for f in found(ledger, now) {
            let Some(why) = mismatch(&f.forecast.distribution, f.value) else {
                continue;
            };
            for b in &f.forecast.frame.setup.behaviours {
                if b.class != Grounding::Rule {
                    continue;
                }
                let flag = RuleFlag {
                    rule: b.behaviour.clone(),
                    entity: f.forecast.question.subject.clone(),
                    forecast: f.forecast.id.clone(),
                    why: why.clone(),
                    at: now,
                };
                let added = self.db.write_sql(|tx| {
                    tx.execute(
                        "INSERT OR IGNORE INTO learn_rule_flags (rule, entity, forecast, why, at)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![
                            flag.rule.as_str(),
                            flag.entity.as_str(),
                            flag.forecast.as_str(),
                            flag.why,
                            now.0
                        ],
                    )
                })?;
                if added == 1 {
                    raised.push(flag);
                }
            }
        }
        Ok(raised)
    }

    /// The flags on a rule, oldest first.
    pub fn rule_flags(&self, rule: &BehaviourId) -> Result<Vec<RuleFlag>> {
        let rows: Vec<(String, String, String, i64)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT entity, forecast, why, at FROM learn_rule_flags
                 WHERE rule = ?1 ORDER BY at, forecast",
            )?;
            q.query_map([rule.as_str()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect()
        })?;
        Ok(rows
            .into_iter()
            .map(|(entity, forecast, why, at)| RuleFlag {
                rule: rule.clone(),
                entity: EntityId::new(entity),
                forecast: ForecastId::new(forecast),
                why,
                at: Time(at),
            })
            .collect())
    }
}
