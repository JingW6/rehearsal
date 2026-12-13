//! Shared by the learn tests: fresh data folders, invented ledger rows and schemas, and
//! replays that answer by rule. None of this is crate code. Every name here is invented,
//! and no test reaches a model.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use kernel::api::{LogId, Row, Store};
use kernel::engine::Frame;
use kernel::ledger::{
    BehaviourKey, Forecast, Loss, Origin, Resolution, Resolved, Score, SettledBy, SetupKey, digest,
};
use kernel::nouns::{BehaviourId, EntityId, KindId, QuestionTemplateId, Span, Time, Value};
use kernel::questions::{AnswerShape, Controller, Distribution, Quantile, Question};
use kernel::schema::{AssumedRange, BehaviourDef, Grounding, Schema, Target};
use memory::{Claim, Episode, Line};
use scoring::ledger::Ledger;
use store::Db;

pub const MAYA: &str = "person/maya";
pub const ODILE: &str = "person/odile";
pub const TOMAS: &str = "person/tomas";
pub const IKE: &str = "person/ike";

/// The kind every test behaviour belongs to.
pub const PERSON: &str = "people/person";
/// A yes-or-no question: does a reply come in time.
pub const REPLY: &str = "people/reply-v1";
/// A number: how many hours a reply takes.
pub const DELAY: &str = "people/delay-v1";

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

pub fn days(n: i64) -> Span {
    Span(n * 86_400)
}

pub fn hours(n: i64) -> Span {
    Span(n * 3_600)
}

pub fn e(id: &str) -> EntityId {
    EntityId::new(id)
}

pub fn b(id: &str) -> BehaviourId {
    BehaviourId::new(id)
}

/// A new, empty folder under the target's scratch space, unique to this process and call.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("learn")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A data folder holding an empty database, copied from one made once per test binary.
pub fn folder(name: &str) -> Db {
    static TEMPLATE: OnceLock<PathBuf> = OnceLock::new();
    let template = TEMPLATE.get_or_init(|| {
        let root = scratch("template");
        drop(Db::create(&root).expect("a template data folder"));
        root
    });
    let root = scratch(name);
    fs::create_dir_all(&root).unwrap();
    fs::copy(
        template.join(store::folder::DB_FILE),
        root.join(store::folder::DB_FILE),
    )
    .unwrap();
    Db::open(&root).expect("the copied data folder opens")
}

/// A data folder for a test that writes many times. It is scratch, so it keeps its
/// journal in memory and skips the disk flush; nothing these tests check is about
/// durability.
pub fn fast_folder(name: &str) -> Db {
    let db = folder(name);
    db.read_sql(|c| {
        c.pragma_update(None, "synchronous", "OFF")?;
        c.pragma_update(None, "journal_mode", "MEMORY")?;
        c.pragma_update(None, "secure_delete", "OFF")
    })
    .unwrap();
    db
}

// ---------------------------------------------------------------------------
// Ledger rows

pub fn yes_no(yes: f64) -> Distribution {
    Distribution::Outcomes(BTreeMap::from([
        ("yes".into(), yes),
        ("no".into(), 1.0 - yes),
    ]))
}

/// A number's range: its 10th, 50th and 90th percentiles.
pub fn range(low: f64, mid: f64, high: f64) -> Distribution {
    Distribution::Quantiles {
        unit: "hours".into(),
        points: vec![
            Quantile {
                level: 0.1,
                value: low,
            },
            Quantile {
                level: 0.5,
                value: mid,
            },
            Quantile {
                level: 0.9,
                value: high,
            },
        ],
    }
}

pub fn yes() -> Value {
    Value::Text("yes".into())
}

pub fn no() -> Value {
    Value::Text("no".into())
}

/// A behaviour as a forecast's set-up names it.
pub fn key(behaviour: &str, class: Grounding, form: &str) -> BehaviourKey {
    BehaviourKey {
        behaviour: b(behaviour),
        class,
        form: form.into(),
        form_version: "1".into(),
    }
}

/// A forecast of `template` about `subject`, opened at `opened` and committed at
/// `committed`, under the behaviours of `setup`. A row is appended at the time it is
/// recorded, so a forecast settled in the same append is committed then.
pub fn forecast(
    template: &str,
    subject: &str,
    opened: Time,
    committed: Time,
    distribution: Distribution,
    setup: Vec<BehaviourKey>,
) -> Forecast {
    let template = QuestionTemplateId::new(template);
    let answer = match &distribution {
        Distribution::Outcomes(_) => AnswerShape::Outcomes(vec!["yes".into(), "no".into()]),
        Distribution::Quantiles { unit, .. } => AnswerShape::Number { unit: unit.clone() },
        Distribution::Decimal { unit, .. } => AnswerShape::Number {
            unit: format!("decimal:{unit}"),
        },
    };
    let question = Question {
        template: template.clone(),
        subject: e(subject),
        opened,
        due: opened.plus(hours(4)),
        answer,
        settle: None,
        observer: Some("test".into()),
        void_if: Vec::new(),
        controlled_by: Controller::Others,
        grace: days(7),
        carriers: Vec::new(),
        stimulus: None,
        conversation: Vec::new(),
    };
    let frame = Frame {
        as_of: opened,
        recorded_at: opened,
        horizon: opened.plus(hours(4)),
        seed: 1,
        setup: SetupKey {
            template,
            observer: None,
            behaviours: setup,
            model: None,
            prompts: None,
        },
    };
    Forecast::new(question, frame, distribution, Origin::Shadow, committed)
}

/// The resolution of `f`, found `found` at `at`.
pub fn resolution(f: &Forecast, found: Value, at: Time) -> Resolution {
    let mut r = Resolution {
        id: String::new(),
        forecast: f.id.clone(),
        found: Resolved::Value(found),
        by: SettledBy::Rule,
        cites: Vec::new(),
        as_of: at,
        recorded_at: at,
    };
    r.id = digest(&r);
    r
}

/// The score of a resolution, with the value given and the baselines given.
pub fn score(f: &Forecast, of: &Resolution, value: f64, baselines: &[(&str, f64)]) -> Score {
    let mut s = Score {
        id: String::new(),
        forecast: f.id.clone(),
        of: of.id.clone(),
        rule: kernel::ledger::Rule::Brier,
        value: Loss::Number(value),
        baselines: baselines
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Loss::Number(*v)))
            .collect(),
        setup: f.frame.setup.digest(),
        recorded_at: of.recorded_at,
    };
    s.id = digest(&s);
    s
}

/// A forecast, its resolution and its score as the ledger computes it from what was
/// found, with these baselines.
pub fn settled(f: &Forecast, found: Value, at: Time, baselines: &[(&str, f64)]) -> Vec<Row> {
    let (_, value) = kernel::ledger::score(&f.distribution, &found).expect("the value fits");
    let r = resolution(f, found, at);
    let s = score(f, &r, value.as_number().unwrap(), baselines);
    vec![Row::Forecast(f.clone()), Row::Resolution(r), Row::Score(s)]
}

/// A forecast, its resolution and a score of the value given.
pub fn scored(
    f: &Forecast,
    found: Value,
    at: Time,
    value: f64,
    baselines: &[(&str, f64)],
) -> Vec<Row> {
    let r = resolution(f, found, at);
    let s = score(f, &r, value, baselines);
    vec![Row::Forecast(f.clone()), Row::Resolution(r), Row::Score(s)]
}

pub fn append(db: &Db, at: Time, rows: Vec<Row>) {
    db.append(LogId::Ledger, at, &rows, None)
        .expect("ledger rows append");
}

pub fn ledger(db: &Db, at: Time) -> Ledger {
    Ledger::read(db, at).expect("the ledger reads")
}

/// One yes-or-no question a day for each person, each settled an hour after it opened,
/// under the behaviours of `setup`. `found(who, day)` says whether it came out "yes";
/// the forecast gives "yes" `p(who, day)`. Returns the forecasts, oldest first.
pub fn daily(
    db: &Db,
    people: &[&str],
    start: Time,
    days_: usize,
    setup: &[BehaviourKey],
    p: impl Fn(&str, usize) -> f64,
    found: impl Fn(&str, usize) -> bool,
) -> Vec<Forecast> {
    let mut out = Vec::new();
    for day in 0..days_ {
        for (n, who) in people.iter().enumerate() {
            let opened = start.plus(days(day as i64)).plus(Span(n as i64));
            let at = opened.plus(hours(1));
            let f = forecast(REPLY, who, opened, at, yes_no(p(who, day)), setup.to_vec());
            let v = if found(who, day) { yes() } else { no() };
            append(db, at, settled(&f, v, at, &[]));
            out.push(f);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Schemas

/// A behaviour of the person kind governing `target`.
pub fn behaviour(id: &str, target: Target, grounding: Grounding, form: &str) -> BehaviourDef {
    BehaviourDef {
        behaviour: b(id),
        kind: KindId::new(PERSON),
        about: String::new(),
        governs: target,
        form: form.into(),
        form_version: "1".into(),
        grounding,
        on: Vec::new(),
        resumes: false,
        reads: Vec::new(),
        emits: Vec::new(),
        settable: Vec::new(),
        params: BTreeMap::new(),
        assumed: None,
        backtest: None,
        active: true,
    }
}

pub fn assumed_range(low: f64, best: f64, high: f64) -> AssumedRange {
    AssumedRange {
        param: "hours".into(),
        low,
        best,
        high,
        sure: 0.5,
    }
}

pub fn schema(behaviours: Vec<BehaviourDef>) -> Schema {
    let mut s = Schema::default();
    for def in behaviours {
        s.behaviours.insert(def.behaviour.clone(), def);
    }
    s
}

pub fn variable(name: &str) -> Target {
    Target::Variable(name.into())
}

// ---------------------------------------------------------------------------
// Memory

/// One record of an episode, from the `mail` source.
pub fn line(record: &str, at: Time, from: &str, text: &str) -> Line {
    Line {
        record: kernel::nouns::EventId::new(record),
        source: kernel::nouns::SourceId::new("mail"),
        at,
        from: from.to_owned(),
        text: text.to_owned(),
    }
}

/// An episode of one record from `who`, alone in its thread.
pub fn note(id: &str, thread: &str, who: &str, at: Time, text: &str) -> Episode {
    Episode {
        id: id.to_owned(),
        thread: thread.to_owned(),
        about: vec![e(who)],
        lines: vec![line(id, at, who, text)],
        importance: 0.3,
    }
}

pub fn claim(about: &str, situation: &str, behaviour: &str) -> Claim {
    Claim {
        about: e(about),
        situation: situation.to_owned(),
        behaviour: behaviour.to_owned(),
    }
}

// ---------------------------------------------------------------------------
// A model that answers from a stored response

/// Gives one stored reply to every call, and keeps every call it was sent.
#[derive(Clone, Default)]
pub struct Fixed {
    reply: std::sync::Arc<String>,
    pub calls: std::sync::Arc<std::sync::Mutex<Vec<kernel::api::Call>>>,
}

impl Fixed {
    pub fn new(reply: &str) -> Fixed {
        Fixed {
            reply: std::sync::Arc::new(reply.to_owned()),
            calls: Default::default(),
        }
    }

    pub fn calls(&self) -> Vec<kernel::api::Call> {
        self.calls.lock().unwrap().clone()
    }
}

impl kernel::api::ModelPort for Fixed {
    fn call(
        &self,
        call: &kernel::api::Call,
    ) -> Result<kernel::api::Reply, kernel::api::ModelError> {
        self.calls.lock().unwrap().push(call.clone());
        Ok(kernel::api::Reply {
            text: (*self.reply).clone(),
            finish_reason: "end_turn".into(),
        })
    }
}

/// The gateway over one stub endpoint, `main`, approved for work data or not, with the
/// prompts given registered and pinned.
pub fn gateway(
    db: std::sync::Arc<Db>,
    model: Fixed,
    approved_for_work: bool,
    prompts: Vec<gateway::Prompt>,
) -> gateway::Gateway {
    use gateway::{Dialect, EndpointSettings, Price, Registry, Settings, Tier};
    let models: BTreeMap<Tier, String> = [Tier::Small, Tier::Mid, Tier::Strong]
        .into_iter()
        .map(|t| (t, format!("{t:?}-model").to_lowercase()))
        .collect();
    let prices = models
        .values()
        .map(|m| {
            (
                m.clone(),
                Price {
                    input: 0.0,
                    output: 0.0,
                },
            )
        })
        .collect();
    let main = EndpointSettings {
        dialect: Dialect::Hosted,
        url: "http://stub.invalid".into(),
        key_env: None,
        approved_for_work,
        models,
        prices,
        batch_percent: None,
        batch_poll_ms: 10,
        timeout_secs: 10,
    };
    let settings = Settings {
        endpoints: [("main".to_owned(), main)].into(),
        sources: BTreeMap::new(),
        personal: "main".into(),
        work: None,
        budget: 100.0,
        check_every: None,
    };
    let mut registry = Registry::default();
    for prompt in prompts {
        let (name, version) = (prompt.name.clone(), prompt.version);
        registry.add(prompt).unwrap();
        registry.pin(&name, version).unwrap();
    }
    let endpoints: BTreeMap<String, std::sync::Arc<dyn gateway::Endpoint>> = [(
        "main".to_owned(),
        std::sync::Arc::new(gateway::Port(model)) as std::sync::Arc<dyn gateway::Endpoint>,
    )]
    .into();
    gateway::Gateway::with_endpoints(db, settings, registry, endpoints).expect("the gateway opens")
}
