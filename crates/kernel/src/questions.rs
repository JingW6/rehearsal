//! Questions: an answer shape fixed in advance, a horizon, the observer that reads the
//! answer, the conditions that void it, and who controls the outcome. With them, the
//! closed set of settle predicates and the three observer results (design §03, §08).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::api::{self, Asked, KernelError, Observer, ObserverFor};
use crate::decimal::{Amount, Decimal, valid_unit};
use crate::nouns::{
    EntityId, Event, EventId, EventType, KindId, QuestionTemplateId, SourceId, Span, Time, Value,
};

/// The days of grace before a question no source can answer goes void (§08).
pub const GRACE: Span = Span(7 * 86_400);

/// The quantile levels `ask` reports for a number.
pub const LEVELS: [f64; 5] = [0.1, 0.25, 0.5, 0.75, 0.9];

/// What an answer can be: one of a set of named outcomes, or a number with a unit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AnswerShape {
    Outcomes(Vec<String>),
    Number { unit: String },
}

impl AnswerShape {
    /// Exact quantities opt in explicitly. Ordinary numbers retain their units.
    pub fn decimal_unit(&self) -> Option<&str> {
        match self {
            Self::Number { unit } => unit.strip_prefix("decimal:"),
            _ => None,
        }
    }
}

/// The closed set of predicates a question settles on, or an attribute is read by. A
/// question opened at `opened` is due at `due`; its window is `(opened, due]`. Each reads
/// only events that name the subject.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Predicate {
    /// `yes` if an event of this type happens in the window, `no` once every source is
    /// read past the due time without one.
    EventBy { event: EventType },
    /// The outcome named for whichever of these event types happens first in the window,
    /// or `otherwise` once every source is read past the due time without any.
    FirstOf {
        events: BTreeMap<String, EventType>,
        otherwise: String,
    },
    /// How many events of this type happen in the window.
    Count { event: EventType },
    /// The time from the opening to the first event of this type, in the answer's unit.
    TimeTo { event: EventType },
    /// The latest value of a field on events of this type, at the due time.
    Latest { event: EventType, field: String },
}

impl Predicate {
    /// The event types it reads.
    pub fn reads(&self) -> Vec<&EventType> {
        match self {
            Predicate::EventBy { event }
            | Predicate::Count { event }
            | Predicate::TimeTo { event }
            | Predicate::Latest { event, .. } => vec![event],
            Predicate::FirstOf { events, .. } => events.values().collect(),
        }
    }
}

/// A condition that voids a question: an event of this type in the window, before the
/// answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoidIf {
    pub event: EventType,
}

/// Who controls the outcome. Where you do, showing you the forecast can change it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Controller {
    You,
    Others,
    Both,
}

/// A question as a pack declares it, before it is asked of one entity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionTemplate {
    pub question: QuestionTemplateId,
    /// The kind of entity it is asked about.
    pub about: KindId,
    #[serde(default)]
    pub text: String,
    pub answer: AnswerShape,
    /// How long after it opens it is due.
    pub horizon: Span,
    /// The kernel predicate that settles it ...
    #[serde(default)]
    pub settle: Option<Predicate>,
    /// ... or the name of an observer supplied in code (a pack's or the library's).
    #[serde(default)]
    pub observer: Option<String>,
    #[serde(default)]
    pub void_if: Vec<VoidIf>,
    pub controlled_by: Controller,
    #[serde(default = "default_grace")]
    pub grace: Span,
}

fn default_grace() -> Span {
    GRACE
}

impl QuestionTemplate {
    /// Ask it of one entity, opened at the stimulus. `carriers` are the sources that could
    /// carry the answer; empty means every source.
    pub fn fill(&self, subject: EntityId, opened: Time, carriers: Vec<SourceId>) -> Question {
        Question {
            template: self.question.clone(),
            subject,
            opened,
            due: opened.plus(self.horizon),
            answer: self.answer.clone(),
            settle: self.settle.clone(),
            observer: self.observer.clone(),
            void_if: self.void_if.clone(),
            controlled_by: self.controlled_by,
            grace: self.grace,
            carriers,
            stimulus: None,
            conversation: Vec::new(),
        }
    }
}

/// A question asked of one entity: an outcome space fixed in advance, a due time, the
/// observer that reads the answer, the conditions that void it and who controls it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub template: QuestionTemplateId,
    pub subject: EntityId,
    pub opened: Time,
    pub due: Time,
    pub answer: AnswerShape,
    pub settle: Option<Predicate>,
    pub observer: Option<String>,
    pub void_if: Vec<VoidIf>,
    pub controlled_by: Controller,
    pub grace: Span,
    pub carriers: Vec<SourceId>,
    /// The record that opened it, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stimulus: Option<EventId>,
    /// The conversation an answer must come in, for an observer that reads one: digests
    /// of the ids that name the stimulus's thread, never the ids themselves, so a
    /// forecast keeps nothing readable of them after erasure. Empty when the stimulus
    /// names no thread, and for a question asked before conversations were kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conversation: Vec<String>,
}

impl Question {
    /// Collect the runs in the question's representation. The original numeric
    /// `api::ask` only accepts binary64 observations.
    pub fn ask(&self, observers: &ObserverFor, logs: &[Log]) -> Result<Asked, KernelError> {
        let Some(unit) = self.answer.decimal_unit() else {
            return api::ask(self, observers, logs);
        };
        let observer = observers(self)
            .ok_or_else(|| KernelError::Refused(format!("nothing can read {}", self.template)))?;
        let mut values = Vec::new();
        let (mut not_yet, mut void) = (0, 0);
        for log in logs {
            match observer.read(log) {
                Reading::Value {
                    value: Value::Decimal(d),
                    ..
                } if d.unit == unit => values.push(d.amount),
                Reading::Value { .. } => {
                    return Err(KernelError::Invalid(format!(
                        "expected a decimal in {unit}"
                    )));
                }
                Reading::NotYet => not_yet += 1,
                Reading::Void(_) => void += 1,
            }
        }
        let distribution =
            Decimal::quantiles(values.iter().collect()).map(|points| Distribution::Decimal {
                unit: unit.to_owned(),
                points: Box::new(points),
            });
        Ok(Asked {
            distribution,
            values: values.len(),
            not_yet,
            void,
        })
    }

    /// The kernel's observer for a question that settles on a predicate.
    pub fn predicate_observer(&self) -> Option<PredicateObserver> {
        let predicate = self.settle.clone()?;
        let unit = match &self.answer {
            AnswerShape::Number { unit } => time_unit(unit).unwrap_or(1),
            AnswerShape::Outcomes(_) => 1,
        };
        Some(PredicateObserver {
            predicate,
            subject: self.subject.clone(),
            opened: self.opened,
            due: self.due,
            grace: self.grace,
            void_if: self.void_if.iter().map(|v| v.event.clone()).collect(),
            unit_seconds: unit,
            decimal_unit: self.answer.decimal_unit().map(str::to_owned),
        })
    }
}

/// Seconds in a unit of time, for answers measured in time.
pub fn time_unit(unit: &str) -> Option<i64> {
    match unit {
        "seconds" => Some(1),
        "minutes" => Some(60),
        "hours" => Some(3_600),
        "days" => Some(86_400),
        "weeks" => Some(604_800),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Readings

/// Why a question has no answer and never will.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoidReason {
    /// The choice it belonged to was not taken.
    NotTaken,
    /// No source could be read past the due time within the grace.
    NotObservable,
    /// The event it measures never came, so there is no number.
    Unanswered,
    /// The content it would be read from was erased.
    Erased,
    /// The question's own void condition: an event of this type.
    Condition(String),
}

/// The three observer results: a value, not yet, or void with a reason.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    Value { value: Value, cites: Vec<EventId> },
    NotYet,
    Void(VoidReason),
}

/// What an observer reads: events, how far every source that could carry the answer has
/// been read, and the time of reading.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Log {
    pub events: Vec<Event>,
    pub read_to: Time,
    pub now: Time,
}

/// A question's predicate bound to its subject and window.
#[derive(Clone, Debug, PartialEq)]
pub struct PredicateObserver {
    pub predicate: Predicate,
    pub subject: EntityId,
    pub opened: Time,
    pub due: Time,
    pub grace: Span,
    pub void_if: Vec<EventType>,
    pub unit_seconds: i64,
    pub decimal_unit: Option<String>,
}

impl PredicateObserver {
    fn pending(&self, log: &Log) -> Reading {
        if log.now > self.due.plus(self.grace) {
            Reading::Void(VoidReason::NotObservable)
        } else {
            Reading::NotYet
        }
    }
}

impl Observer for PredicateObserver {
    fn read(&self, log: &Log) -> Reading {
        let mut window: Vec<&Event> = log
            .events
            .iter()
            .filter(|e| e.touches(&self.subject) && self.opened < e.at && e.at <= self.due)
            .collect();
        window.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
        let reads = self.predicate.reads();
        let answers = |e: &&&Event| reads.contains(&&e.kind);

        // The first event that answers, for the predicates that stop at one.
        let first = match &self.predicate {
            Predicate::Count { .. } | Predicate::Latest { .. } => None,
            _ => window.iter().find(answers).copied(),
        };
        // The question's own void condition, if it came before the answer.
        if let Some(void) = window.iter().find(|e| self.void_if.contains(&e.kind))
            && first.is_none_or(|a| void.at <= a.at)
        {
            return Reading::Void(VoidReason::Condition(void.kind.to_string()));
        }
        if window.iter().any(|e| e.erased && reads.contains(&&e.kind)) {
            return Reading::Void(VoidReason::Erased);
        }
        let read_past_due = log.read_to >= self.due;
        let value = |value: Value, cites: Vec<EventId>| Reading::Value { value, cites };

        match &self.predicate {
            Predicate::EventBy { .. } => match first {
                Some(e) => value(Value::Text("yes".into()), vec![e.id.clone()]),
                None if read_past_due => value(Value::Text("no".into()), vec![]),
                None => self.pending(log),
            },
            Predicate::FirstOf { events, otherwise } => match first {
                Some(e) => {
                    let outcome = events
                        .iter()
                        .find(|(_, t)| **t == e.kind)
                        .map(|(o, _)| o.clone());
                    value(Value::Text(outcome.unwrap_or_default()), vec![e.id.clone()])
                }
                None if read_past_due => value(Value::Text(otherwise.clone()), vec![]),
                None => self.pending(log),
            },
            Predicate::TimeTo { .. } => match first {
                Some(e) => {
                    let span = e.at.since(self.opened).0 as f64 / self.unit_seconds as f64;
                    value(Value::Number(span), vec![e.id.clone()])
                }
                None if read_past_due => Reading::Void(VoidReason::Unanswered),
                None => self.pending(log),
            },
            Predicate::Count { .. } if read_past_due => {
                let hits: Vec<EventId> = window
                    .iter()
                    .filter(answers)
                    .map(|e| e.id.clone())
                    .collect();
                value(Value::Number(hits.len() as f64), hits)
            }
            Predicate::Latest { field, .. } if read_past_due => {
                let latest = log
                    .events
                    .iter()
                    .filter(|e| {
                        e.touches(&self.subject) && e.at <= self.due && reads.contains(&&e.kind)
                    })
                    .filter(|e| e.fields.contains_key(field))
                    .filter(|e| {
                        self.decimal_unit.as_deref().is_none_or(|unit| {
                            e.fields.get("currency").and_then(Value::as_text) == Some(unit)
                        })
                    })
                    .max_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
                let Some(e) = latest else {
                    return Reading::Void(VoidReason::NotObservable);
                };
                let observation = if let Some(unit) = &self.decimal_unit {
                    let Some(amount) = e.fields[field].as_text().and_then(|s| s.parse().ok())
                    else {
                        return Reading::Void(VoidReason::NotObservable);
                    };
                    Value::Decimal(Box::new(Amount {
                        unit: unit.clone(),
                        amount,
                    }))
                } else {
                    e.fields[field].clone()
                };
                value(observation, vec![e.id.clone()])
            }
            Predicate::Count { .. } | Predicate::Latest { .. } => self.pending(log),
        }
    }
}

/// Read an attribute with its observer: the predicate over every event naming the
/// entity up to `as_of`. `None` is unknown.
pub fn read_attribute(
    predicate: &Predicate,
    entity: &EntityId,
    events: &[Event],
    as_of: Time,
) -> Option<Value> {
    let named = || {
        events
            .iter()
            .filter(|e| e.touches(entity) && e.at <= as_of && !e.erased)
    };
    match predicate {
        Predicate::Latest { event, field } => named()
            .filter(|e| e.kind == *event && e.fields.contains_key(field))
            .max_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)))
            .map(|e| e.fields[field].clone()),
        Predicate::Count { event } => Some(Value::Number(
            named().filter(|e| e.kind == *event).count() as f64,
        )),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Distributions

/// One quantile of a number: the value below which `level` of the mass lies.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quantile {
    pub level: f64,
    pub value: f64,
}

/// An answer before it is known: probabilities over named outcomes, or a range given by
/// quantiles for a number.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Distribution {
    Outcomes(BTreeMap<String, f64>),
    Quantiles {
        unit: String,
        points: Vec<Quantile>,
    },
    /// Exact amounts at the 10th, 25th, 50th, 75th and 90th percentiles.
    Decimal {
        unit: String,
        points: Box<[Decimal; 5]>,
    },
}

impl Distribution {
    /// Problems with this distribution as an answer to a question of this shape.
    pub fn problems(&self, shape: &AnswerShape) -> Vec<String> {
        let mut out = Vec::new();
        match (self, shape) {
            (Distribution::Outcomes(p), AnswerShape::Outcomes(names)) => {
                let mut given: Vec<&String> = p.keys().collect();
                let mut wanted: Vec<&String> = names.iter().collect();
                given.sort();
                wanted.sort();
                if given != wanted {
                    out.push(format!(
                        "outcomes {given:?} are not the question's {wanted:?}"
                    ));
                }
                if p.values().any(|v| !(0.0..=1.0).contains(v)) {
                    out.push("a probability is outside 0 to 1".into());
                }
                if (p.values().sum::<f64>() - 1.0).abs() > 1e-9 {
                    out.push("the probabilities do not sum to 1".into());
                }
            }
            (Distribution::Decimal { unit, points }, _) => {
                if !valid_unit(unit) || shape.decimal_unit() != Some(unit) {
                    out.push("expected the question's exact decimal unit".into());
                }
                if !points.is_sorted() {
                    out.push("quantiles must never fall in value".into());
                }
            }
            (Distribution::Quantiles { unit, points }, AnswerShape::Number { unit: wanted })
                if shape.decimal_unit().is_none() =>
            {
                if unit != wanted {
                    out.push(format!(
                        "the unit is {unit}, and the question's is {wanted}"
                    ));
                }
                if points.is_empty() {
                    out.push("a number needs at least one quantile".into());
                }
                if points
                    .iter()
                    .any(|q| !(q.level > 0.0 && q.level < 1.0) || !q.value.is_finite())
                {
                    out.push(
                        "a quantile level is outside 0 to 1, or its value is not finite".into(),
                    );
                }
                if points
                    .windows(2)
                    .any(|w| w[0].level >= w[1].level || w[0].value > w[1].value)
                {
                    out.push("quantiles must rise in level and never fall in value".into());
                }
            }
            _ => out.push("the distribution is not in the question's answer shape".into()),
        }
        out
    }
}

/// The empirical quantile (linear between order statistics) of sorted values.
pub fn quantile(sorted: &[f64], level: f64) -> f64 {
    let at = level * (sorted.len() - 1) as f64;
    let (lo, hi) = (at.floor() as usize, at.ceil() as usize);
    sorted[lo] + (sorted[hi] - sorted[lo]) * (at - lo as f64)
}
