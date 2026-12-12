//! The judge as an observer (Build 4; design §03 "Observer", §08 "What the judge may
//! settle"): a model with no tools reads a reply against a fixed rubric and names one of
//! its outcomes.
//!
//! The judge reads only a question whose template names a rubric as its observer and has
//! no predicate. Everything but the reading of the reply is the kernel's: the window, the
//! void condition, erasure, silence and the grace are read by the kernel's predicate
//! observer for "a reply came", and only the reply that answers it is put to the model.
//! No reply by the due time is void, unanswered: there is no stance to read.

use std::collections::BTreeMap;

use gateway::{Content, Gateway, Outcome, Request};
use kernel::api::{BaselinesFor, Observer, ObserverFor, Settled, predicate_observers, settle};
use kernel::nouns::{EntityId, Event, EventId, SourceId, Time, Value};
use kernel::questions::{
    AnswerShape, Log, Predicate, PredicateObserver, Question, Reading, VoidReason,
};
use memory::Memory;
use schemars::JsonSchema;
use serde::Deserialize;
use store::Db;

use crate::JudgeError;
use crate::checks::{self, Check};
use crate::rubric::Rubric;

/// What the judge reads a reply with: the outcome a reply shows under a rubric, or none
/// yet. `asked` is the message it answers, when there is one.
pub trait Verdict {
    fn verdict(
        &self,
        rubric: &Rubric,
        reply: &Event,
        asked: Option<&Event>,
        at: Time,
    ) -> Option<String>;
}

/// Where the text of a record is read from.
pub trait Texts {
    fn text(&self, record: &EventId) -> Option<(SourceId, String)>;
}

impl Texts for Memory<'_> {
    fn text(&self, record: &EventId) -> Option<(SourceId, String)> {
        self.record_text(record)
            .ok()
            .flatten()
            .map(|l| (l.source, l.text))
    }
}

/// The judge's reading of one question: the kernel's window over "a reply came", then
/// the reply put to a verdict.
pub struct JudgeObserver<'a> {
    rubric: &'a Rubric,
    window: PredicateObserver,
    subject: EntityId,
    opened: Time,
    verdict: &'a dyn Verdict,
}

impl<'a> JudgeObserver<'a> {
    /// The judge's observer for a question, if the judge may settle it: the question has
    /// no predicate, its template names this rubric, and its outcomes are the rubric's.
    pub fn for_question(
        q: &Question,
        rubric: &'a Rubric,
        verdict: &'a dyn Verdict,
    ) -> Option<JudgeObserver<'a>> {
        if q.settle.is_some() || q.observer.as_deref() != Some(rubric.rubric.as_str()) {
            return None;
        }
        let AnswerShape::Outcomes(names) = &q.answer else {
            return None;
        };
        let mut asked: Vec<&String> = names.iter().collect();
        let mut has: Vec<String> = rubric.outcome_names();
        asked.sort();
        has.sort();
        if asked != has.iter().collect::<Vec<_>>() {
            return None;
        }
        let window = Question {
            settle: Some(Predicate::EventBy {
                event: rubric.reads.clone(),
            }),
            ..q.clone()
        }
        .predicate_observer()?;
        Some(JudgeObserver {
            rubric,
            window,
            subject: q.subject.clone(),
            opened: q.opened,
            verdict,
        })
    }
}

impl Observer for JudgeObserver<'_> {
    fn read(&self, log: &Log) -> Reading {
        let reply = match self.window.read(log) {
            Reading::Value { cites, .. } => match cites.first() {
                Some(id) => log.events.iter().find(|e| e.id == *id),
                None => return Reading::Void(VoidReason::Unanswered),
            },
            other => return other,
        };
        let Some(reply) = reply else {
            return Reading::NotYet;
        };
        let asked = log
            .events
            .iter()
            .filter(|e| {
                self.rubric.asked.contains(&e.kind)
                    && e.touches(&self.subject)
                    && e.at <= self.opened
                    && !e.erased
            })
            .max_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
        match self.verdict.verdict(self.rubric, reply, asked, log.now) {
            Some(outcome) if self.rubric.outcomes.iter().any(|m| m.outcome == outcome) => {
                Reading::Value {
                    value: Value::Text(outcome),
                    cites: vec![reply.id.clone()],
                }
            }
            _ => Reading::NotYet,
        }
    }
}

/// The judge's typed reply.
#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Judged {
    /// One outcome of the rubric, by its name.
    pub outcome: String,
}

/// The judge over the gateway: rubrics whose prompts are pinned at their versions, the
/// texts of records, and the data folder its judgements and checks are kept in.
pub struct Judge<'a> {
    gateway: &'a Gateway,
    db: &'a Db,
    texts: &'a dyn Texts,
    rubrics: BTreeMap<String, Rubric>,
}

impl<'a> Judge<'a> {
    /// The judge for these rubrics. Each rubric's prompt must be pinned in the gateway at
    /// the rubric's version with the rubric's wording, and a rubric version held here
    /// before must read the same.
    pub fn new(
        gateway: &'a Gateway,
        db: &'a Db,
        texts: &'a dyn Texts,
        rubrics: Vec<Rubric>,
    ) -> Result<Judge<'a>, JudgeError> {
        let mut problems = Vec::new();
        let mut by_name = BTreeMap::new();
        for r in rubrics {
            problems.extend(r.problems());
            match gateway.registry().pinned(&r.prompt_name()) {
                Some(p) if *p == r.prompt() => {}
                _ => problems.push(format!(
                    "{} version {} has no judge prompt pinned at that version",
                    r.rubric, r.version
                )),
            }
            if by_name.insert(r.rubric.clone(), r).is_some() {
                problems.push("a rubric is given twice".into());
            }
        }
        if !problems.is_empty() {
            return Err(JudgeError::Rubric(problems));
        }
        checks::make(db)?;
        checks::hold_rubrics(db, &by_name.values().cloned().collect::<Vec<_>>())?;
        Ok(Judge {
            gateway,
            db,
            texts,
            rubrics: by_name,
        })
    }

    pub fn rubric(&self, name: &str) -> Option<&Rubric> {
        self.rubrics.get(name)
    }

    /// The judge's observer for a question, or none: the judge never reads a question
    /// whose template names no rubric, or one with a predicate.
    pub fn observer(&self, q: &Question) -> Option<Box<dyn Observer + '_>> {
        let rubric = self.rubrics.get(q.observer.as_deref()?)?;
        JudgeObserver::for_question(q, rubric, self).map(|o| Box::new(o) as Box<dyn Observer>)
    }

    /// What can settle a question: the kernel's predicate observer, else the judge.
    pub fn observers(&self) -> Box<ObserverFor<'_>> {
        let kernel = predicate_observers();
        Box::new(move |q: &Question| kernel(q).or_else(|| self.observer(q)))
    }

    /// Settle every open question as of `as_of` with the kernel's observers and the
    /// judge, then number the judged settlements and put one in twenty to you.
    pub fn settle(
        &self,
        as_of: Time,
        baselines: &BaselinesFor,
    ) -> Result<(Settled, Vec<Check>), JudgeError> {
        let settled = settle(self.db, as_of, &*self.observers(), baselines)?;
        Ok((settled, checks::put(self.db, as_of)?))
    }

    fn request(&self, rubric: &Rubric, reply: &Event, asked: Option<&Event>) -> Option<Request> {
        let (source, text) = self.texts.text(&reply.id)?;
        let mut request = Request::new(rubric.prompt_name(), 0).with(Content::record(
            source,
            reply.id.as_str(),
            format!("The reply:\n{text}"),
        ));
        if let Some((source, text)) = asked.and_then(|a| self.texts.text(&a.id)) {
            request = request.with(Content::record(
                source,
                asked.expect("asked").id.as_str(),
                format!("The message it answers:\n{text}"),
            ));
        }
        Some(request)
    }
}

impl Verdict for Judge<'_> {
    fn verdict(
        &self,
        rubric: &Rubric,
        reply: &Event,
        asked: Option<&Event>,
        at: Time,
    ) -> Option<String> {
        if let Ok(Some((_, outcome))) = checks::judged(self.db, &rubric.rubric, reply.id.as_str()) {
            return Some(outcome);
        }
        let stopped = checks::agreement(self.db, &rubric.rubric, rubric.version)
            .map(|a| a.stopped)
            .unwrap_or(true);
        if stopped {
            return None;
        }
        let request = self.request(rubric, reply, asked)?;
        let answer = self.gateway.call::<Judged>(&request).ok()?;
        let Outcome::Value(Judged { outcome }) = answer.outcome else {
            return None;
        };
        if !rubric.outcomes.iter().any(|m| m.outcome == outcome) {
            return None;
        }
        checks::keep_judgement(self.db, rubric, reply.id.as_str(), &outcome, at).ok()?;
        Some(outcome)
    }
}
