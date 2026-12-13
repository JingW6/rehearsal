//! Each kind of component behind the kernel trait it extends (design §03 "Extension
//! points"): an observer is a [`kernel::api::Observer`], a source a
//! [`kernel::api::Source`], a form builds a [`kernel::api::Behaviour`], and a policy
//! chooses from ledger scores. Values cross as JSON in the kernel's serde form.
//!
//! Whatever a component returns is checked here before anyone sees it: a reading, a
//! page or a list of events that does not parse is a failure, a form's events must be of
//! the types its behaviour declares it emits, and a policy must choose one of the
//! candidates it was given.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, RwLock};

use kernel::api::{Behaviour, Cursor, Observer, Page, Source, SourceError};
use kernel::engine::{Declared, FormMaker, Forms, Rng, View};
use kernel::nouns::{BehaviourId, Event, EventType, Input as Settable, Value};
use kernel::questions::{Log, Reading};
use kernel::schema::{BehaviourDef, Grounding, Target};
use serde::{Deserialize, Serialize};

use crate::run::{Input, Model, Running};
use crate::{Kind, Refusal};

// ---------------------------------------------------------------------------
// Observer

/// A code observer: how a question is settled, beyond the closed set of predicates.
pub struct CodeObserver {
    running: Arc<Running>,
    name: String,
}

impl CodeObserver {
    pub fn new(running: Arc<Running>, name: &str) -> CodeObserver {
        CodeObserver {
            running,
            name: name.to_owned(),
        }
    }

    /// The reading, or why there is none.
    pub fn try_read(&self, log: &Log) -> Result<Reading, Refusal> {
        let input = serde_json::to_string(log).map_err(|e| Refusal::Failed(e.to_string()))?;
        let out = self
            .running
            .call(&self.name, Kind::Observer, Input::Text(&input), None)?;
        serde_json::from_str(&out)
            .map_err(|e| Refusal::Failed(format!("its answer is not a reading: {e}")))
    }
}

impl Observer for CodeObserver {
    /// A component that fails leaves its question open: "not yet", never a guessed value
    /// or a void it did not find. The failure is kept on the running pack.
    fn read(&self, log: &Log) -> Reading {
        self.try_read(log).unwrap_or_else(|e| {
            self.running.note(format!("observer {}: {e}", self.name));
            Reading::NotYet
        })
    }
}

// ---------------------------------------------------------------------------
// Source

/// A code source: a reader for bytes the host read for it. It never reads anything itself.
pub struct CodeSource {
    running: Arc<Running>,
    name: String,
    data: Vec<u8>,
}

impl CodeSource {
    pub fn new(running: Arc<Running>, name: &str, data: Vec<u8>) -> CodeSource {
        CodeSource {
            running,
            name: name.to_owned(),
            data,
        }
    }
}

impl Source for CodeSource {
    fn read(&self, cursor: &Cursor) -> Result<Page, SourceError> {
        let input = serde_json::to_string(cursor).map_err(|e| SourceError(e.to_string()))?;
        let out = self
            .running
            .call(
                &self.name,
                Kind::Source,
                Input::Read(&input, &self.data),
                None,
            )
            .map_err(|e| SourceError(format!("source {}: {e}", self.name)))?;
        let page: Page = serde_json::from_str(&out).map_err(|e| {
            SourceError(format!(
                "source {}: its answer is not a page: {e}",
                self.name
            ))
        })?;
        if page.next.source != cursor.source {
            return Err(SourceError(format!(
                "source {}: it answered for another source",
                self.name
            )));
        }
        Ok(page)
    }
}

// ---------------------------------------------------------------------------
// Form

#[derive(Serialize)]
struct React<'a> {
    view: &'a View,
    trigger: &'a Event,
    seed: u64,
    params: &'a BTreeMap<String, Value>,
}

/// A behaviour whose formula is a code form.
pub struct CodeForm {
    running: Arc<Running>,
    name: String,
    declared: Declared,
    emits: Vec<EventType>,
    params: BTreeMap<String, Value>,
    model: Option<Model>,
}

impl CodeForm {
    /// The behaviour `def` runs on this form. Its `form_version` must be the component's
    /// content hash, so its set-up key names the code that made each forecast.
    pub fn new(
        running: Arc<Running>,
        def: &BehaviourDef,
        params: &BTreeMap<String, Value>,
        model: Option<Model>,
    ) -> Result<CodeForm, String> {
        let (component, _) = running
            .components()
            .find(|(c, k)| *k == Kind::Form && c.is(&running.pack, &def.form))
            .ok_or_else(|| format!("pack {} runs no form {}", running.pack, def.form))?;
        let version = format!("sha256:{}", component.hash);
        if def.form_version != version {
            return Err(format!(
                "a behaviour on code form {} must declare form_version {version}, its content hash",
                def.form
            ));
        }
        let mut all = def.params.clone();
        all.extend(params.clone());
        Ok(CodeForm {
            name: def.form.clone(),
            running,
            declared: Declared::from_def(def),
            emits: def.emits.clone(),
            params: all,
            model,
        })
    }

    /// The events it causes, or why there are none.
    pub fn try_react(
        &self,
        view: &View,
        trigger: &Event,
        seed: u64,
    ) -> Result<Vec<Event>, Refusal> {
        let input = serde_json::to_string(&React {
            view,
            trigger,
            seed,
            params: &self.params,
        })
        .map_err(|e| Refusal::Failed(e.to_string()))?;
        let out = self.running.call(
            &self.name,
            Kind::Form,
            Input::Text(&input),
            self.model.clone(),
        )?;
        let events: Vec<Event> = serde_json::from_str(&out)
            .map_err(|e| Refusal::Failed(format!("its answer is not a list of events: {e}")))?;
        if let Some(e) = events.iter().find(|e| !self.emits.contains(&e.kind)) {
            return Err(Refusal::Failed(format!(
                "it emitted {}, which its behaviour does not declare",
                e.kind
            )));
        }
        Ok(events)
    }
}

impl Behaviour for CodeForm {
    fn governs(&self) -> &Target {
        &self.declared.governs
    }

    fn grounding(&self) -> Grounding {
        self.declared.grounding
    }

    fn settable(&self) -> &[Settable] {
        &self.declared.settable
    }

    /// One draw from the run's seeded stream is the component's seed. A component that
    /// fails, or steps outside what it declared, causes nothing; the failure is kept.
    fn react(&self, view: &View, trigger: &Event, rng: &mut Rng) -> Vec<Event> {
        let seed = rng.next_u64();
        self.try_react(view, trigger, seed).unwrap_or_else(|e| {
            self.running.note(format!("form {}: {e}", self.name));
            Vec::new()
        })
    }
}

/// The running code forms a [`FormMaker`] can build from, by form name. The kernel's form
/// makers are plain functions, so the forms of the running packs are found here.
fn registry() -> &'static RwLock<BTreeMap<String, Arc<Running>>> {
    static FORMS: OnceLock<RwLock<BTreeMap<String, Arc<Running>>>> = OnceLock::new();
    FORMS.get_or_init(Default::default)
}

fn make(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    let running = registry()
        .read()
        .expect("forms")
        .get(&def.form)
        .cloned()
        .ok_or_else(|| format!("code form {} is not running", def.form))?;
    Ok(Box::new(CodeForm::new(running, def, params, None)?))
}

/// The maker every code form is added under.
pub const MAKER: FormMaker = make;

/// Add the forms of running packs to `forms`, under the names behaviours use for them
/// (`pack/component`).
pub fn add_forms(running: &[Arc<Running>], forms: &mut Forms) {
    let mut reg = registry().write().expect("forms");
    for r in running {
        for (c, kind) in r.components() {
            if kind == Kind::Form {
                let name = format!("{}/{}", r.pack, c.component);
                reg.insert(name.clone(), r.clone());
                forms.add(&name, MAKER);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Selection policy

/// One behaviour a policy may choose, with its score on the questions scored under every
/// candidate (lower is better), and how many it settled.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub behaviour: BehaviourId,
    pub grounding: Grounding,
    pub score: Option<f64>,
    pub settled: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scores {
    pub governs: Target,
    pub candidates: Vec<Candidate>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chosen {
    active: BehaviourId,
}

/// A code selection policy: a pure function of ledger scores.
pub struct CodePolicy {
    running: Arc<Running>,
    name: String,
}

impl CodePolicy {
    pub fn new(running: Arc<Running>, name: &str) -> CodePolicy {
        CodePolicy {
            running,
            name: name.to_owned(),
        }
    }

    /// The behaviour it makes active. It may only choose a candidate.
    pub fn choose(&self, scores: &Scores) -> Result<BehaviourId, Refusal> {
        let input = serde_json::to_string(scores).map_err(|e| Refusal::Failed(e.to_string()))?;
        let out = self
            .running
            .call(&self.name, Kind::Policy, Input::Text(&input), None)?;
        let chosen: Chosen = serde_json::from_str(&out)
            .map_err(|e| Refusal::Failed(format!("its answer is not a choice: {e}")))?;
        if !scores
            .candidates
            .iter()
            .any(|c| c.behaviour == chosen.active)
        {
            return Err(Refusal::Failed(format!(
                "it chose {}, which is not a candidate",
                chosen.active
            )));
        }
        Ok(chosen.active)
    }
}
