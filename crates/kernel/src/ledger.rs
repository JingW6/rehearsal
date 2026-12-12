//! The ledger: forecasts, resolutions, correction rows, scores and the set-up key they
//! are kept under (§03 "Forecast", §08 "Track record key").

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::decimal::{Amount, Decimal, valid_unit};
use crate::engine::Frame;
use crate::nouns::{BehaviourId, EventId, EventType, ForecastId, QuestionTemplateId, Time, Value};
use crate::questions::{Distribution, Quantile, Question, VoidReason};
use crate::schema::{Grounding, Schema};

/// The hex SHA-256 of a value's canonical JSON. Ids of ledger rows and set-up keys.
pub fn digest<T: Serialize>(value: &T) -> String {
    let bytes = serde_json::to_vec(value).expect("ledger values serialize");
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// One behaviour in a set-up: its class and its form's version.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BehaviourKey {
    pub behaviour: BehaviourId,
    pub class: Grounding,
    pub form: String,
    pub form_version: String,
}

/// A named observer as a set-up key holds it: its name, its version and the event types
/// it reads. The kernel cannot see inside code, so whoever supplies the observer declares
/// this, and raises the version whenever what it reads, or how, changes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ObserverKey {
    pub observer: String,
    pub version: String,
    pub reads: Vec<EventType>,
}

/// What a track record belongs to: the question template with its version, the named
/// observer that settles it with its version, the behaviours with their class and form
/// version, the model and the prompt set. Not the as-of date, not the seed, and not the
/// pack's content hash.
///
/// A key with no named observer is written as it was before keys held one, so a key
/// stored then reads back under the digest it was filed under.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupKey {
    pub template: QuestionTemplateId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observer: Option<ObserverKey>,
    pub behaviours: Vec<BehaviourKey>,
    pub model: Option<String>,
    pub prompts: Option<String>,
}

impl SetupKey {
    /// The set-up of a question template: the named observer that settles it, if any,
    /// as `observers` declares it, and every active behaviour its answer can depend on,
    /// found by following the events its predicate, its observer and its void conditions
    /// read back through what behaviours emit and react to.
    ///
    /// No key for a template the schema does not hold, or one settled by an observer
    /// `observers` does not declare: its inputs could not be followed.
    pub fn for_template(
        schema: &Schema,
        template: &QuestionTemplateId,
        observers: &[ObserverKey],
        model: Option<String>,
        prompts: Option<String>,
    ) -> Result<SetupKey, String> {
        let q = schema
            .questions
            .get(template)
            .ok_or_else(|| format!("question {template} is not declared"))?;
        let observer = match (&q.settle, &q.observer) {
            (None, Some(name)) => Some(
                observers
                    .iter()
                    .find(|o| o.observer == *name)
                    .map(|o| {
                        let mut o = o.clone();
                        o.reads.sort();
                        o.reads.dedup();
                        o
                    })
                    .ok_or_else(|| {
                        format!(
                            "question {template} is settled by {name}, which declares nothing \
                             it reads"
                        )
                    })?,
            ),
            _ => None,
        };
        let mut events: BTreeSet<&EventType> = q.void_if.iter().map(|v| &v.event).collect();
        if let Some(p) = &q.settle {
            events.extend(p.reads());
        }
        if let Some(o) = &observer {
            events.extend(&o.reads);
        }
        let mut chosen: BTreeSet<&BehaviourId> = BTreeSet::new();
        loop {
            let before = chosen.len();
            for b in schema.behaviours.values().filter(|b| b.active) {
                if b.emits.iter().any(|e| events.contains(e)) && chosen.insert(&b.behaviour) {
                    events.extend(&b.on);
                }
            }
            if chosen.len() == before {
                break;
            }
        }
        let behaviours = chosen
            .into_iter()
            .map(|id| {
                let b = &schema.behaviours[id];
                BehaviourKey {
                    behaviour: b.behaviour.clone(),
                    class: b.grounding,
                    form: b.form.clone(),
                    form_version: b.form_version.clone(),
                }
            })
            .collect();
        Ok(SetupKey {
            template: template.clone(),
            observer,
            behaviours,
            model,
            prompts,
        })
    }

    /// The key a score is filed under. The order behaviours and an observer's reads are
    /// listed in does not change it.
    pub fn digest(&self) -> String {
        let mut sorted = self.clone();
        sorted.behaviours.sort();
        if let Some(o) = sorted.observer.as_mut() {
            o.reads.sort();
            o.reads.dedup();
        }
        digest(&sorted)
    }
}

/// Where a forecast came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Simulation,
    Shadow,
    Nudge,
    Commitment,
    Backtest,
}

/// A distribution over a question's answer under a frame, written before the answer
/// exists.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Forecast {
    pub id: ForecastId,
    pub question: Question,
    pub frame: Frame,
    pub distribution: Distribution,
    pub origin: Origin,
    pub committed_at: Time,
}

impl Forecast {
    /// A forecast, its id the digest of everything else in it.
    pub fn new(
        question: Question,
        frame: Frame,
        distribution: Distribution,
        origin: Origin,
        committed_at: Time,
    ) -> Forecast {
        let mut f = Forecast {
            id: ForecastId::new(""),
            question,
            frame,
            distribution,
            origin,
            committed_at,
        };
        f.id = ForecastId::new(digest(&f));
        f
    }
}

/// What a resolution found: a value, or void with a reason.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolved {
    Value(Value),
    Void(VoidReason),
}

/// Who settled it: by rule (a kernel predicate), by a named observer such as the judge,
/// or by you.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettledBy {
    Rule,
    Observer(String),
    You,
}

/// What happened, with the records that show it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Resolution {
    pub id: String,
    pub forecast: ForecastId,
    pub found: Resolved,
    pub by: SettledBy,
    pub cites: Vec<EventId>,
    pub as_of: Time,
    pub recorded_at: Time,
}

/// Late evidence: replaces an earlier resolution or correction in every score. The row
/// it replaces stays.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Correction {
    pub id: String,
    pub forecast: ForecastId,
    /// The id of the resolution or correction it replaces.
    pub replaces: String,
    pub found: Resolved,
    pub by: SettledBy,
    pub cites: Vec<EventId>,
    pub as_of: Time,
    pub recorded_at: Time,
}

/// The rule a shape is ranked on: Brier for named outcomes, pinball loss over the
/// quantiles for a number. Lower is better. A pack cannot add one.
///
/// Each score is stored with its rule's name, and the name says which convention the
/// score was computed under. Scores under different rules never pool: a pinball loss is
/// in the unit of its question's number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// [`brier`]: half the squared error summed over the named outcomes, from 0 to 1.
    #[serde(rename = "brier_v2")]
    Brier,
    Pinball,
    /// The first convention, used until issue #58: the squared error summed over the
    /// named outcomes without halving, from 0 to 2. It is exactly twice [`Rule::Brier`]
    /// on every forecast. Rows stored under it keep the name `brier`, and nothing writes
    /// it any more. [`Score::restated`] reads such a row in the current convention.
    #[serde(rename = "brier")]
    BrierSummed,
}

/// The old numeric representation stays byte-for-byte identical. An exact
/// loss always travels with its unit, including on baseline and correction rows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Loss {
    Number(f64),
    Decimal(Box<Amount>),
}

impl Loss {
    pub fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            Self::Decimal(_) => None,
        }
    }

    /// Mixed representations or different decimal units have no common mean.
    pub fn mean<'a>(values: impl IntoIterator<Item = &'a Self>) -> Option<Self> {
        let xs: Vec<_> = values.into_iter().collect();
        match xs.first()? {
            Self::Number(_) => {
                let sum = xs.iter().map(|x| x.as_number()).sum::<Option<f64>>()?;
                Some(Self::Number(sum / xs.len() as f64))
            }
            Self::Decimal(first) => {
                let amounts = xs
                    .iter()
                    .map(|x| match x {
                        Self::Decimal(d) if d.unit == first.unit => Some(&d.amount),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(Self::Decimal(Box::new(Amount {
                    unit: first.unit.clone(),
                    amount: Decimal::mean(&amounts),
                })))
            }
        }
    }
}

impl PartialOrd for Loss {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.partial_cmp(b),
            (Self::Decimal(a), Self::Decimal(b)) if a.unit == b.unit => {
                Some(a.amount.cmp(&b.amount))
            }
            _ => None,
        }
    }
}

impl std::fmt::Display for Loss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(n) => write!(f, "{n}"),
            Self::Decimal(d) => write!(f, "{d}"),
        }
    }
}

/// A forecast's score against what was found, with the same score for each baseline,
/// filed under the forecast's set-up key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Score {
    pub id: String,
    pub forecast: ForecastId,
    /// The resolution or correction it scores.
    pub of: String,
    pub rule: Rule,
    pub value: Loss,
    pub baselines: BTreeMap<String, Loss>,
    /// The digest of the forecast's set-up key.
    pub setup: String,
    pub recorded_at: Time,
}

impl Score {
    /// The score in the current convention. A row stored under [`Rule::BrierSummed`] is
    /// halved, its value and its baselines alike, and named [`Rule::Brier`]. Halving is
    /// exact, so the result is what [`brier`] gives on the same forecast. Any other score
    /// is returned as stored. The stored row itself does not change.
    pub fn restated(mut self) -> Score {
        if self.rule == Rule::BrierSummed {
            self.rule = Rule::Brier;
            for loss in std::iter::once(&mut self.value).chain(self.baselines.values_mut()) {
                if let Loss::Number(v) = loss {
                    *v /= 2.0;
                }
            }
        }
        self
    }
}

/// The Brier score (§08 "Ranking metric"): half the squared error summed over the named
/// outcomes, where an outcome left out counts as given nothing. It runs from 0 (all on
/// what happened) to 1 (all on something else), however many outcomes there are.
///
/// With two outcomes it is (p − y)², where p is the probability given to either outcome
/// and y is 1 if that outcome happened and 0 if not. So 80% on what happened scores
/// 0.04, 62% scores 0.1444, and an even 50% scores 0.25 either way.
pub fn brier(p: &BTreeMap<String, f64>, outcome: &str) -> f64 {
    let missed = if p.contains_key(outcome) { 0.0 } else { 1.0 };
    let summed = p
        .iter()
        .map(|(k, v)| (v - f64::from(u8::from(k == outcome))).powi(2))
        .sum::<f64>()
        + missed;
    summed / 2.0
}

/// Pinball loss, averaged over the quantiles.
pub fn pinball(points: &[Quantile], y: f64) -> f64 {
    let total: f64 = points
        .iter()
        .map(|q| {
            let d = y - q.value;
            if d >= 0.0 {
                q.level * d
            } else {
                (q.level - 1.0) * d
            }
        })
        .sum();
    total / points.len().max(1) as f64
}

/// Score a distribution on the rule its shape is ranked on. `None` when the value does
/// not fit the shape.
pub fn score(distribution: &Distribution, value: &Value) -> Option<(Rule, Loss)> {
    match (distribution, value) {
        (Distribution::Outcomes(p), Value::Text(outcome)) => {
            Some((Rule::Brier, Loss::Number(brier(p, outcome))))
        }
        (Distribution::Quantiles { unit, points }, Value::Number(y))
            if !unit.starts_with("decimal:") =>
        {
            Some((Rule::Pinball, Loss::Number(pinball(points, *y))))
        }
        (Distribution::Decimal { unit, points }, Value::Decimal(d))
            if valid_unit(unit) && *unit == d.unit && points.is_sorted() =>
        {
            Some((
                Rule::Pinball,
                Loss::Decimal(Box::new(Amount {
                    unit: unit.clone(),
                    amount: d.amount.pinball(points),
                })),
            ))
        }
        _ => None,
    }
}
