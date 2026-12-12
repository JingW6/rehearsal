//! Rubrics: the data half of the judge (design §03 "A stance rubric is the data half of an
//! observer"). A pack keeps each in `rubrics/`, names it in `adds.rubrics`, and a question
//! template names it as its `observer`. A revision is a new version; the judge prompt of
//! a rubric is pinned to that version, so a reworded rubric is never read under an old
//! version's name.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use gateway::{Kind, Prompt, Registry, RegistryError, Tier};
use kernel::nouns::EventType;
use serde::{Deserialize, Serialize};

/// One outcome of a rubric and what a reply must show to be read as it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meaning {
    pub outcome: String,
    pub means: String,
}

/// A fixed rubric, as a pack declares it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rubric {
    /// `pack/name`, as a question template's `observer` names it.
    pub rubric: String,
    pub version: u32,
    pub about: String,
    /// The event whose record the judge reads: the reply.
    pub reads: EventType,
    /// The events that are what you asked, the latest of which before the question
    /// opened goes in the prompt beside the reply.
    #[serde(default)]
    pub asked: Vec<EventType>,
    pub outcomes: Vec<Meaning>,
}

/// The instructions every judge prompt starts with. The rubric follows.
const INSTRUCTIONS: &str = "You read one reply a person sent, and the message it answers \
when that is given, and you name the one outcome of the rubric below that the reply shows. \
Read only what the reply says about what was asked. Do not judge character, tone, sincerity \
or feelings, and do not guess at what the person thinks beyond what they wrote. When no \
outcome fits better, name the one for a reply that is neither for nor against.";

impl Rubric {
    /// The name of its judge prompt in the registry.
    pub fn prompt_name(&self) -> String {
        format!("judge/{}", self.rubric)
    }

    /// The outcomes, in the rubric's order.
    pub fn outcome_names(&self) -> Vec<String> {
        self.outcomes.iter().map(|m| m.outcome.clone()).collect()
    }

    /// Its judge prompt: fixed instructions and the rubric, at the rubric's version, for
    /// a mid-tier model, with no tools (a judge call is refused any).
    pub fn prompt(&self) -> Prompt {
        let mut instructions = format!(
            "{INSTRUCTIONS}\n\nRubric {} version {}: {}.\n",
            self.rubric, self.version, self.about
        );
        for m in &self.outcomes {
            instructions.push_str(&format!("- \"{}\": {}\n", m.outcome, m.means));
        }
        Prompt {
            name: self.prompt_name(),
            version: self.version,
            kind: Kind::Judge,
            tier: Tier::Mid,
            max_tokens: 50,
            instructions,
        }
    }

    /// What is wrong with it, if anything.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let named = self.rubric.split_once('/').is_some_and(|(p, n)| {
            let ok = |s: &str| {
                !s.is_empty()
                    && s.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-'
                    })
            };
            ok(p) && ok(n)
        });
        if !named {
            out.push(format!("`{}` is not a pack/name", self.rubric));
        }
        if self.version == 0 {
            out.push(format!("{}: versions start at 1", self.rubric));
        }
        if self.outcomes.len() < 2 {
            out.push(format!(
                "{}: a rubric names two outcomes or more",
                self.rubric
            ));
        }
        let mut seen = BTreeSet::new();
        for m in &self.outcomes {
            if !seen.insert(m.outcome.as_str()) {
                out.push(format!(
                    "{}: outcome {} is named twice",
                    self.rubric, m.outcome
                ));
            }
            if m.outcome.trim().is_empty() || m.means.trim().is_empty() {
                out.push(format!(
                    "{}: every outcome has a name and says what it means",
                    self.rubric
                ));
            }
        }
        out
    }
}

/// The rubrics in a pack folder's `rubrics/`, in file order. A file that does not read,
/// or a rubric with problems, is an error naming the file.
pub fn load(pack_dir: &Path) -> Result<Vec<Rubric>, Vec<String>> {
    let dir = pack_dir.join("rubrics");
    let mut files: Vec<_> = match fs::read_dir(&dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "yaml" || x == "yml"))
            .collect(),
        Err(_) => return Ok(Vec::new()),
    };
    files.sort();
    let mut rubrics = Vec::new();
    let mut problems = Vec::new();
    for path in files {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let read = fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_saphyr::from_str::<Rubric>(&text).map_err(|e| e.to_string()));
        match read {
            Ok(r) => {
                problems.extend(
                    r.problems()
                        .into_iter()
                        .map(|p| format!("rubrics/{name}: {p}")),
                );
                rubrics.push(r);
            }
            Err(e) => problems.push(format!("rubrics/{name}: {e}")),
        }
    }
    if problems.is_empty() {
        Ok(rubrics)
    } else {
        Err(problems)
    }
}

/// Register each rubric's judge prompt and pin it to the rubric's version.
pub fn register(registry: &mut Registry, rubrics: &[Rubric]) -> Result<(), RegistryError> {
    for r in rubrics {
        registry.add(r.prompt())?;
        registry.pin(&r.prompt_name(), r.version)?;
    }
    Ok(())
}
