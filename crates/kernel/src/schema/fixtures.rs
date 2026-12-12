//! A pack's fixtures: a tiny invented world, the readings its questions must settle to,
//! and the seeded run it must reproduce. Read from `fixtures/` in the pack folder.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::Pack;
use super::load::read_yaml;
use crate::engine::{self, Frame, World};
use crate::ledger::{ObserverKey, SetupKey};
use crate::nouns::{
    Choice, ChoiceTemplateId, Entity, EntityId, Event, QuestionTemplateId, Relation, Time, Value,
};
use crate::questions::{Log, Reading, VoidReason};

/// The world file: entities, relations and the observed log.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorldFile {
    #[serde(default)]
    entities: Vec<Entity>,
    #[serde(default)]
    relations: Vec<Relation>,
    #[serde(default)]
    events: Vec<Event>,
}

/// What a settle case must read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expect {
    NotYet,
    Value(Value),
    Void(VoidReason),
}

impl Expect {
    pub fn matches(&self, reading: &Reading) -> bool {
        match (self, reading) {
            (Expect::NotYet, Reading::NotYet) => true,
            (Expect::Value(want), Reading::Value { value, .. }) => want == value,
            (Expect::Void(want), Reading::Void(got)) => want == got,
            _ => false,
        }
    }
}

/// One question read over the fixture world's observed events, as of `now`, with every
/// source read up to `read_to`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettleCase {
    pub question: QuestionTemplateId,
    pub subject: EntityId,
    pub opened: Time,
    pub now: Time,
    pub read_to: Time,
    pub expect: Expect,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RunFile {
    frame: RunFrame,
    /// The question template whose set-up key the frame carries.
    question: QuestionTemplateId,
    choice: RunChoice,
    runs: u64,
    expected: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RunFrame {
    as_of: Time,
    recorded_at: Time,
    horizon: Time,
    seed: u64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RunChoice {
    template: ChoiceTemplateId,
    subject: EntityId,
}

/// The pack's seeded run: a frame, a choice, how many runs, and the file holding the log
/// it must reproduce byte for byte.
#[derive(Clone, Debug, PartialEq)]
pub struct RunFixture {
    pub frame: Frame,
    pub choice: Choice,
    pub runs: u64,
    pub expected: String,
}

/// A pack's fixtures, checked against its schema.
#[derive(Clone, Debug, PartialEq)]
pub struct Fixtures {
    pub world: World,
    /// The observed log.
    pub events: Vec<Event>,
    pub settles: Vec<SettleCase>,
    pub run: Option<RunFixture>,
}

impl Fixtures {
    /// What a run from this frame starts from.
    pub fn history(&self, frame: &Frame) -> Vec<Event> {
        engine::history(&self.events, frame.as_of, frame.recorded_at)
    }

    /// The observed log as an observer reads it at `now`, with every source read to
    /// `read_to`.
    pub fn log(&self, now: Time, read_to: Time) -> Log {
        let known = self
            .events
            .iter()
            .filter(|e| e.recorded_at <= now && e.at <= now)
            .collect();
        Log {
            events: engine::collapse(known),
            read_to,
            now,
        }
    }
}

/// Read and check `fixtures/` of a loaded pack. Every problem is returned.
pub fn load_fixtures(pack: &Pack) -> Result<Fixtures, Vec<String>> {
    let dir = pack.dir.join("fixtures");
    if !dir.is_dir() {
        return Err(vec![
            "there is no fixtures/ folder, so nothing replays: the pack stays at tier 1".into(),
        ]);
    }
    let mut r = Vec::new();
    let read = |file: &str, r: &mut Vec<String>| -> Option<String> {
        let path = dir.join(file);
        path.is_file()
            .then(|| path.display().to_string())
            .or_else(|| {
                r.push(format!("fixtures/{file} is missing"));
                None
            })
    };
    let world: WorldFile = match read("world.yaml", &mut r) {
        Some(path) => read_yaml(Path::new(&path)).unwrap_or_else(|e| {
            r.push(format!("fixtures/world.yaml: {e}"));
            WorldFile::default()
        }),
        None => WorldFile::default(),
    };
    let settles: Vec<SettleCase> = if dir.join("settle.yaml").is_file() {
        read_yaml(&dir.join("settle.yaml")).unwrap_or_else(|e| {
            r.push(format!("fixtures/settle.yaml: {e}"));
            Vec::new()
        })
    } else {
        Vec::new()
    };
    let raw_run: Option<RunFile> = if dir.join("run.yaml").is_file() {
        read_yaml(&dir.join("run.yaml"))
            .map_err(|e| r.push(format!("fixtures/run.yaml: {e}")))
            .ok()
    } else {
        None
    };

    let schema = &pack.full;
    let entities: BTreeMap<EntityId, Entity> = world
        .entities
        .iter()
        .map(|e| (e.id.clone(), e.clone()))
        .collect();
    if entities.len() != world.entities.len() {
        r.push("fixtures/world.yaml: an entity id is used twice".into());
    }
    for e in &world.entities {
        match schema.kinds.get(&e.kind) {
            None => r.push(format!(
                "fixtures: entity {} is of kind {}, which is not declared",
                e.id, e.kind
            )),
            Some(kind) => {
                for key in e.keys.keys().filter(|k| !kind.keys.contains(k)) {
                    r.push(format!(
                        "fixtures: entity {} has key `{key}`, which {} does not name",
                        e.id, e.kind
                    ));
                }
                for attr in e.stated.keys() {
                    match kind.attributes.get(attr) {
                        None => r.push(format!(
                            "fixtures: entity {} states `{attr}`, which {} does not have",
                            e.id, e.kind
                        )),
                        Some(a) if a.observer.is_some() => r.push(format!(
                            "fixtures: entity {} states `{attr}`, which an observer reads",
                            e.id
                        )),
                        Some(_) => {}
                    }
                }
            }
        }
    }
    for rel in &world.relations {
        let kind_of = |id: &EntityId| entities.get(id).map(|e| &e.kind);
        match schema.relation_types.get(&rel.kind) {
            None => r.push(format!(
                "fixtures: relation type {} is not declared",
                rel.kind
            )),
            Some(t) if kind_of(&rel.from) != Some(&t.from) || kind_of(&rel.to) != Some(&t.to) => r
                .push(format!(
                    "fixtures: relation {} from {} to {} does not join a {} to a {}",
                    rel.kind, rel.from, rel.to, t.from, t.to
                )),
            Some(_) => {}
        }
    }
    let mut ids = BTreeSet::new();
    for e in &world.events {
        if !ids.insert(&e.id) {
            r.push(format!("fixtures: event id {} is used twice", e.id));
        }
        if e.recorded_at < e.at {
            r.push(format!(
                "fixtures: event {} is recorded before it happened",
                e.id
            ));
        }
        if e.entities.is_empty() || e.entities.iter().any(|x| !entities.contains_key(x)) {
            r.push(format!(
                "fixtures: event {} names an entity not in the world",
                e.id
            ));
        }
        match schema.event_types.get(&e.kind) {
            None => r.push(format!(
                "fixtures: event {} is of type {}, which is not declared",
                e.id, e.kind
            )),
            Some(t) => {
                for (field, v) in &e.fields {
                    if !t.fields.contains_key(field) || !v.is_finite() {
                        r.push(format!(
                            "fixtures: event {} has field `{field}`, not declared or not finite",
                            e.id
                        ));
                    }
                }
            }
        }
    }

    let run = raw_run.and_then(|raw| {
        // The seeded run is replayed, never scored, and the kernel cannot see what a
        // named observer reads: its question is keyed as if it read every event type.
        let unseen: Vec<ObserverKey> = schema
            .questions
            .get(&raw.question)
            .and_then(|q| q.observer.clone())
            .map(|observer| ObserverKey {
                observer,
                version: String::new(),
                reads: schema.event_types.keys().cloned().collect(),
            })
            .into_iter()
            .collect();
        let setup = SetupKey::for_template(schema, &raw.question, &unseen, None, None);
        let template = schema.choices.get(&raw.choice.template);
        if let Err(why) = &setup {
            r.push(format!("fixtures/run.yaml: {why}"));
        }
        if template.is_none() {
            r.push(format!(
                "fixtures/run.yaml: choice {} is not declared",
                raw.choice.template
            ));
        }
        if !entities.contains_key(&raw.choice.subject) {
            r.push(format!(
                "fixtures/run.yaml: {} is not in the world",
                raw.choice.subject
            ));
        }
        Some(RunFixture {
            frame: Frame {
                as_of: raw.frame.as_of,
                recorded_at: raw.frame.recorded_at,
                horizon: raw.frame.horizon,
                seed: raw.frame.seed,
                setup: setup.ok()?,
            },
            choice: template?.fill(raw.choice.subject),
            runs: raw.runs,
            expected: raw.expected,
        })
    });

    if !r.is_empty() {
        return Err(r);
    }
    let mut events = world.events;
    events.sort_by(|a, b| (a.recorded_at, a.at, &a.id).cmp(&(b.recorded_at, b.at, &b.id)));
    let world = World {
        schema: schema.clone(),
        entities,
        relations: world.relations,
    };
    Ok(Fixtures {
        world,
        events,
        settles,
        run,
    })
}
