//! The pack check of the rubric point (tier 2; design §03 "What a pack is"): every rubric
//! reads and is listed in the manifest, every question that names an observer names one
//! of them with the same outcomes, and every settle case of such a question reads as
//! expected when the judge's stored replies are replayed. No check reaches a model.
//!
//! The judge's fixtures sit beside the kernel's in `fixtures/`: `records.yaml` holds the
//! text of each record the judge reads, and `judge.yaml` what the judge said of each
//! reply under each rubric version.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use kernel::nouns::{Event, Time};
use kernel::questions::QuestionTemplate;
use kernel::schema::Pack;
use kernel::schema::fixtures::Fixtures;
use serde::Deserialize;

use crate::observe::{JudgeObserver, Judged, Verdict};
use crate::rubric::{self, Rubric};

/// The point's name in a pack report.
pub const POINT: &str = "rubric";

/// The text of one record, as `fixtures/records.yaml` holds it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordText {
    pub record: String,
    pub source: String,
    pub from: String,
    pub text: String,
}

/// One stored judge reply, as `fixtures/judge.yaml` holds it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredReply {
    pub rubric: String,
    pub version: u32,
    pub record: String,
    /// The reply as the model gave it.
    pub reply: String,
}

fn read_list<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Vec<T>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_saphyr::from_str(&text).map_err(|e| e.to_string())
}

/// The record texts in a pack's fixtures.
pub fn record_texts(pack_dir: &Path) -> Result<Vec<RecordText>, String> {
    read_list(&pack_dir.join("fixtures").join("records.yaml"))
        .map_err(|e| format!("fixtures/records.yaml: {e}"))
}

/// The stored judge replies in a pack's fixtures.
pub fn stored_replies(pack_dir: &Path) -> Result<Vec<StoredReply>, String> {
    read_list(&pack_dir.join("fixtures").join("judge.yaml"))
        .map_err(|e| format!("fixtures/judge.yaml: {e}"))
}

/// The judge replayed from stored replies: a reply with no text, or no stored reply, has
/// no verdict.
struct Replayed {
    texts: BTreeSet<String>,
    replies: BTreeMap<(String, u32, String), String>,
}

impl Verdict for Replayed {
    fn verdict(
        &self,
        rubric: &Rubric,
        reply: &Event,
        _: Option<&Event>,
        _: Time,
    ) -> Option<String> {
        if !self.texts.contains(reply.id.as_str()) {
            return None;
        }
        let stored =
            self.replies
                .get(&(rubric.rubric.clone(), rubric.version, reply.id.0.clone()))?;
        serde_json::from_str::<Judged>(stored)
            .ok()
            .map(|j| j.outcome)
    }
}

/// The rubric a question template is read by, if it names an observer.
fn named<'r>(q: &QuestionTemplate, rubrics: &'r [Rubric]) -> Option<Result<&'r Rubric, String>> {
    let name = q.observer.as_deref()?;
    Some(rubrics.iter().find(|r| r.rubric == name).ok_or_else(|| {
        format!(
            "question {} names observer `{name}`, and no rubric in rubrics/ is called that",
            q.question
        )
    }))
}

/// The rubric point's problems in a pack and its fixtures; none means it passes.
pub fn check(pack: &Pack, fixtures: &Fixtures) -> Vec<String> {
    let mut out = Vec::new();
    let rubrics = match rubric::load(&pack.dir) {
        Ok(r) => r,
        Err(problems) => return problems,
    };
    let declared: BTreeSet<&str> = rubrics.iter().map(|r| r.rubric.as_str()).collect();
    let listed: BTreeSet<&str> = pack
        .manifest
        .adds
        .as_ref()
        .and_then(|a| a.others.get("rubrics"))
        .map(|l| l.iter().map(String::as_str).collect())
        .unwrap_or_default();
    if pack.manifest.adds.is_some() && declared != listed {
        out.push(format!(
            "adds.rubrics lists {listed:?}, and rubrics/ holds {declared:?}"
        ));
    }
    for r in &rubrics {
        for event in std::iter::once(&r.reads).chain(&r.asked) {
            if !pack.full.event_types.contains_key(event) {
                out.push(format!(
                    "{} reads {event}, which no kind declares",
                    r.rubric
                ));
            }
        }
    }
    for q in pack.schema.questions.values() {
        match named(q, &rubrics) {
            None => {}
            Some(Err(e)) => out.push(e),
            Some(Ok(r)) => {
                let mut want = r.outcome_names();
                want.sort();
                let mut has = match &q.answer {
                    kernel::questions::AnswerShape::Outcomes(o) => o.clone(),
                    kernel::questions::AnswerShape::Number { .. } => Vec::new(),
                };
                has.sort();
                if want != has {
                    out.push(format!(
                        "question {} names {}, and its outcomes {has:?} are not the rubric's {want:?}",
                        q.question, r.rubric
                    ));
                }
            }
        }
    }

    let texts = match record_texts(&pack.dir) {
        Ok(t) => t,
        Err(e) => {
            out.push(e);
            return out;
        }
    };
    let stored = match stored_replies(&pack.dir) {
        Ok(s) => s,
        Err(e) => {
            out.push(e);
            return out;
        }
    };
    let have: BTreeSet<String> = texts.iter().map(|t| t.record.clone()).collect();
    for s in &stored {
        if !have.contains(&s.record) {
            out.push(format!(
                "fixtures/judge.yaml: a reply for {} has no text in fixtures/records.yaml",
                s.record
            ));
        }
    }
    let replayed = Replayed {
        texts: have,
        replies: stored
            .into_iter()
            .map(|s| ((s.rubric, s.version, s.record), s.reply))
            .collect(),
    };
    for (n, case) in fixtures.settles.iter().enumerate() {
        let Some(template) = pack.full.questions.get(&case.question) else {
            continue; // the kernel reports it
        };
        let Some(Ok(rubric)) = named(template, &rubrics) else {
            continue;
        };
        let at = format!(
            "settle case {} ({} of {})",
            n + 1,
            case.question,
            case.subject
        );
        let question = template.fill(case.subject.clone(), case.opened, Vec::new());
        let Some(observer) = JudgeObserver::for_question(&question, rubric, &replayed) else {
            out.push(format!("{at}: the judge cannot read it"));
            continue;
        };
        let reading = kernel::api::Observer::read(&observer, &fixtures.log(case.now, case.read_to));
        if !case.expect.matches(&reading) {
            out.push(format!(
                "{at}: expected {:?}, read {reading:?}",
                case.expect
            ));
        }
    }
    out
}
