use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::support::t;
use gateway::{
    Dialect, Endpoint, EndpointSettings, Gateway, Port, Price, Registry, Settings, SourceSettings,
    Tier,
};
use judge::Judge;
use kernel::api::{Call, LogId, ModelError, ModelPort, Reply, Row, Store, commit};
use kernel::engine::Frame;
use kernel::ledger::{Forecast, Origin, SetupKey};
use kernel::nouns::{EntityId, Event, EventId, EventType, QuestionTemplateId, SourceId, Time};
use kernel::questions::Distribution;
use memory::{Episode, Line, Memory};
use store::Db;

/// Answers every judge call with "5", and keeps count.
#[derive(Clone, Default)]
struct Five(Arc<Mutex<usize>>);

impl ModelPort for Five {
    fn call(&self, _: &Call) -> Result<Reply, ModelError> {
        *self.0.lock().unwrap() += 1;
        Ok(Reply {
            text: "{\"outcome\":\"5\"}".into(),
            finish_reason: "end_turn".into(),
        })
    }
}

fn gateway(db: Arc<Db>, rubric: &judge::Rubric) -> Gateway {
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
    let settings = Settings {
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
    };
    let mut registry = Registry::default();
    judge::rubric::register(&mut registry, std::slice::from_ref(rubric)).unwrap();
    let endpoints: BTreeMap<String, Arc<dyn Endpoint>> = [(
        "main".to_owned(),
        Arc::new(Port(Five::default())) as Arc<dyn Endpoint>,
    )]
    .into();
    Gateway::with_endpoints(db, settings, registry, endpoints).unwrap()
}

fn event(id: &str, kind: &str, at: Time) -> Event {
    Event {
        id: EventId::new(id),
        kind: EventType::new(kind),
        at,
        recorded_at: at,
        entities: vec![EntityId::new("maya")],
        fields: BTreeMap::new(),
        content_key: None,
        supersedes: None,
        deleted: false,
        erased: false,
    }
}

/// A data folder where Maya replied to a message and the judge settled her stance: the
/// first judged settlement, so it is put to you.
pub fn judged_folder(root: &Path) {
    let db = Arc::new(Db::open(root).unwrap());
    let pack = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people");
    let rubric = judge::rubric::load(&pack).unwrap().remove(0);
    let gateway = gateway(db.clone(), &rubric);
    let (asked, replied) = (t("2026-11-02T09:00:00Z"), t("2026-11-02T09:30:00Z"));

    let memory = Memory::open(&db).unwrap();
    let line = |record: &str, at, from: &str, text: &str| Line {
        record: EventId::new(record),
        source: SourceId::new("mail"),
        at,
        from: from.into(),
        text: text.into(),
    };
    memory
        .store_episode(
            &Episode {
                id: "ep-1".into(),
                thread: "t1".into(),
                about: vec![EntityId::new("maya")],
                lines: vec![
                    line("m-1", asked, "me", "Could you take the vendor review?"),
                    line("r-1", replied, "maya", "Yes, I will take it this week."),
                ],
                importance: 0.5,
            },
            replied,
        )
        .unwrap();
    db.append(
        LogId::Observed,
        asked,
        &[Row::Event(event("m-1", "people/message", asked))],
        None,
    )
    .unwrap();
    db.append(
        LogId::Observed,
        replied,
        &[Row::Event(event("r-1", "people/replied", replied))],
        None,
    )
    .unwrap();

    let judge = Judge::new(&gateway, &db, &memory, vec![rubric]).unwrap();
    let template = kernel::schema::load_pack(&pack, &[])
        .unwrap()
        .full
        .questions[&QuestionTemplateId::new("people/stance-v1")]
        .clone();
    let question = template.fill(EntityId::new("maya"), asked, Vec::new());
    let frame = Frame {
        as_of: asked,
        recorded_at: asked,
        horizon: question.due,
        seed: 1,
        setup: SetupKey {
            observer: None,
            template: question.template.clone(),
            behaviours: Vec::new(),
            model: None,
            prompts: None,
        },
    };
    let spread = Distribution::Outcomes(
        ["1", "2", "3", "4", "5"]
            .iter()
            .map(|o| (o.to_string(), 0.2))
            .collect(),
    );
    let f = Forecast::new(question, frame, spread, Origin::Shadow, asked);
    commit(&*db, &f, &*judge.observers()).unwrap();
    let (_, put) = judge
        .settle(t("2026-11-02T12:00:00Z"), &|_| Vec::new())
        .unwrap();
    assert_eq!(put.len(), 1, "the first judged settlement is put to you");
}
