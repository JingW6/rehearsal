//! Shared by the judge's tests: fresh data folders, an invented exchange of messages and
//! replies, forecasts on the people pack's questions, and a model port that answers judge
//! calls from stored replies. None of this is crate code, and every name and text here
//! is invented. No test reaches a model.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use gateway::{
    Dialect, Endpoint, EndpointSettings, Gateway, Port, Price, Registry, Settings, SourceSettings,
    Tier,
};
use judge::{Rubric, Texts};
use kernel::api::{Call, LogId, ModelError, ModelPort, Reply, Row, Store, commit};
use kernel::engine::Frame;
use kernel::ledger::{Forecast, Origin, SetupKey};
use kernel::nouns::{
    EntityId, Event, EventId, EventType, QuestionTemplateId, SourceId, Span, Time,
};
use kernel::questions::{Distribution, QuestionTemplate};
use kernel::schema::{Pack, load_pack};
use store::Db;

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

pub fn hours(n: i64) -> Span {
    Span(n * 3_600)
}

pub fn days(n: i64) -> Span {
    Span(n * 86_400)
}

/// Monday 4 May 2026, 09:00 UTC: the first message.
pub fn start() -> Time {
    t("2026-05-04T09:00:00Z")
}

pub fn pack_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people")
}

pub fn pack() -> Pack {
    load_pack(&pack_dir(), &[]).expect("the people pack loads")
}

pub fn template(pack: &Pack, id: &str) -> QuestionTemplate {
    pack.full.questions[&QuestionTemplateId::new(id)].clone()
}

pub fn stance_rubric() -> Rubric {
    judge::rubric::load(&pack_dir())
        .expect("the rubrics load")
        .into_iter()
        .find(|r| r.rubric == "people/stance")
        .expect("the stance rubric")
}

/// The stance rubric reworded as a new version.
pub fn revised(r: &Rubric) -> Rubric {
    let mut r = r.clone();
    r.version += 1;
    r.outcomes[2].means =
        "neither for nor against: a question back, or a bare acknowledgement".into();
    r
}

/// A new, empty data folder under the target's scratch space.
pub fn folder(name: &str) -> Arc<Db> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("judge")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    Arc::new(Db::create(&dir).expect("a new data folder"))
}

// ---------------------------------------------------------------------------
// The model

/// Answers each judge call with the outcome stored for the reply it carries (the first
/// record in the prompt), and keeps every call. A call with none stored fails.
#[derive(Clone, Default)]
pub struct Stored {
    pub outcomes: Arc<Mutex<BTreeMap<String, String>>>,
    pub calls: Arc<Mutex<Vec<Call>>>,
}

impl Stored {
    pub fn store(&self, record: &str, outcome: &str) {
        self.outcomes
            .lock()
            .unwrap()
            .insert(record.to_owned(), outcome.to_owned());
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }
}

pub fn first_record(prompt: &str) -> Option<&str> {
    let from = prompt.find("record=\"")? + "record=\"".len();
    let len = prompt[from..].find('"')?;
    Some(&prompt[from..from + len])
}

impl ModelPort for Stored {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        self.calls.lock().unwrap().push(call.clone());
        let record = first_record(&call.prompt).ok_or_else(|| ModelError("no record".into()))?;
        let outcome = self
            .outcomes
            .lock()
            .unwrap()
            .get(record)
            .cloned()
            .ok_or_else(|| ModelError("no stored reply for this call".into()))?;
        Ok(Reply {
            text: format!("{{\"outcome\":\"{outcome}\"}}"),
            finish_reason: "end_turn".into(),
        })
    }
}

pub fn settings() -> Settings {
    let models: BTreeMap<Tier, String> = [Tier::Small, Tier::Mid, Tier::Strong]
        .into_iter()
        .map(|t| (t, format!("{}-model", t.name())))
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
        dialect: Dialect::Local,
        url: "http://stored.invalid".into(),
        key_env: None,
        approved_for_work: false,
        models,
        prices,
        batch_percent: None,
        batch_poll_ms: 10,
        timeout_secs: 10,
    };
    Settings {
        endpoints: [("main".to_owned(), main)].into(),
        sources: [(
            SourceId::new("mail"),
            SourceSettings {
                work: false,
                endpoint: None,
            },
        )]
        .into(),
        personal: "main".into(),
        work: None,
        budget: 1.0,
        check_every: None,
    }
}

/// The gateway over the data folder, its one endpoint the stored replies, with these
/// rubrics' judge prompts pinned.
pub fn gateway(db: Arc<Db>, model: &Stored, rubrics: &[Rubric]) -> Gateway {
    let mut registry = Registry::default();
    judge::rubric::register(&mut registry, rubrics).expect("the judge prompts register");
    let endpoints: BTreeMap<String, Arc<dyn Endpoint>> = [(
        "main".to_owned(),
        Arc::new(Port(model.clone())) as Arc<dyn Endpoint>,
    )]
    .into();
    Gateway::with_endpoints(db, settings(), registry, endpoints).expect("the gateway opens")
}

// ---------------------------------------------------------------------------
// The exchange

/// The texts of records, by id.
#[derive(Default)]
pub struct Book(pub BTreeMap<EventId, (SourceId, String)>);

impl Texts for Book {
    fn text(&self, record: &EventId) -> Option<(SourceId, String)> {
        self.0.get(record).cloned()
    }
}

/// A book the judge reads while a test goes on adding to it.
#[derive(Default)]
pub struct Shared(pub std::cell::RefCell<Book>);

impl Texts for Shared {
    fn text(&self, record: &EventId) -> Option<(SourceId, String)> {
        self.0.borrow().0.get(record).cloned()
    }
}

pub fn event(id: &str, kind: &str, at: Time, who: &str) -> Event {
    Event {
        id: EventId::new(id),
        kind: EventType::new(kind),
        at,
        recorded_at: at,
        entities: vec![EntityId::new(who)],
        fields: BTreeMap::new(),
        content_key: None,
        supersedes: None,
        deleted: false,
        erased: false,
    }
}

/// One message to `who` and their reply half an hour later, on day `i` from the start,
/// with both texts in the book. Returns the message's time.
pub fn exchange(db: &Db, book: &mut Book, who: &str, i: i64) -> Time {
    let at = start().plus(days(i));
    let (ask, reply) = (format!("ask-{who}-{i}"), format!("reply-{who}-{i}"));
    book.0.insert(
        EventId::new(&ask),
        (
            SourceId::new("mail"),
            format!("Could you take item {i} of the plan?"),
        ),
    );
    book.0.insert(
        EventId::new(&reply),
        (
            SourceId::new("mail"),
            format!("Yes, I will take item {i} this week."),
        ),
    );
    db.append(
        LogId::Observed,
        at,
        &[Row::Event(event(&ask, "people/message", at, who))],
        None,
    )
    .unwrap();
    let back = at.plus(Span(1_800));
    db.append(
        LogId::Observed,
        back,
        &[Row::Event(event(&reply, "people/replied", back, who))],
        None,
    )
    .unwrap();
    at
}

/// A forecast on a question of the pack about `who`, opened at `opened`, spread evenly.
pub fn forecast(q: &QuestionTemplate, who: &str, opened: Time) -> Forecast {
    let question = q.fill(EntityId::new(who), opened, Vec::new());
    let names = match &question.answer {
        kernel::questions::AnswerShape::Outcomes(o) => o.clone(),
        _ => unreachable!("the pack's judged questions have named outcomes"),
    };
    let share = 1.0 / names.len() as f64;
    let frame = Frame {
        as_of: opened,
        recorded_at: opened,
        horizon: question.due,
        seed: 1,
        setup: SetupKey {
            template: question.template.clone(),
            observer: None,
            behaviours: Vec::new(),
            model: None,
            prompts: None,
        },
    };
    Forecast::new(
        question,
        frame,
        Distribution::Outcomes(names.into_iter().map(|n| (n, share)).collect()),
        Origin::Shadow,
        opened,
    )
}

/// Forecast stance on the exchanges of days `days`, each committed at its message, in
/// order, through these observers. The observed events must already be in the log.
pub fn commit_stances(
    db: &Db,
    observers: &kernel::api::ObserverFor,
    who: &str,
    days_of: std::ops::Range<i64>,
) -> Vec<Forecast> {
    let stance = template(&pack(), "people/stance-v1");
    days_of
        .map(|i| {
            let f = forecast(&stance, who, start().plus(days(i)));
            commit(db, &f, observers).expect("the forecast commits");
            f
        })
        .collect()
}
