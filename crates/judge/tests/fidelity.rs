//! Done when 2: the fidelity test of package 2.3 runs on the people pack end to end, on
//! stored responses.
//!
//! An invented world of two people who reply to you, each with a stance by topic, is
//! recorded the way the app records it: messages and replies in the observed log, and
//! each exchange as an episode in memory. The pack's own questions settle it: whether
//! and how late a reply came by the kernel's predicates, and its stance by the judge
//! against the pack's rubric, on stored judge replies. Each person's card is built by the
//! persona builder as of their cut. The persona's replies are stored per card, message
//! and seed, as package 2.3's own tests store them, and replayed through the gateway.

mod support;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use evals::Refused;
use evals::fidelity::{self, Case, Outcome, Report, Run, Verdict};
use evals::persona::{ByGateway, Card};
use evals::split::Split;
use gateway::{
    Dialect, Endpoint, EndpointSettings, Gateway, Kind, Port, Price, Prompt, Registry, Settings,
    SourceSettings, Tier,
};
use judge::{Judge, Texts};
use kernel::api::{Call, Cursor, Cut, LogId, ModelError, ModelPort, Reply, Row, Store, commit};
use kernel::engine::Rng;
use kernel::ledger::{Forecast, Origin, Resolved, SettledBy};
use kernel::nouns::{EntityId, Event, EventId, EventType, SourceId, Span, Time, Value};
use kernel::questions::{Log, QuestionTemplate, Reading};
use memory::persona::Situation;
use memory::{Claim, Episode, Line, Memory};
use store::Db;
use support::{folder, forecast, pack, stance_rubric, t, template};

const SEED: u64 = 20_261_211;
/// Persona replies per message in this test. The app's default is 20.
const SAMPLES: usize = 5;
const PERSONA: &str = "fidelity/stance";
const TOPICS: [&str; 3] = ["budget", "launch", "hiring"];
const BUCKETS: [&str; 3] = ["within_hour", "within_day", "later"];
/// A card budget with room for every line a person wrote.
const ALL: usize = 1_000_000;

/// What a person does on each topic, as the beliefs you state about them say.
const DOES: [&str; 5] = [
    "refuses and argues against it",
    "doubts it and sets a condition first",
    "asks a question back before answering",
    "agrees once given more time",
    "agrees and takes it on",
];

/// One invented person: how many replies they give you, and their stance on each topic,
/// kept 85% of the time.
#[derive(Clone, Copy)]
struct Who {
    name: &'static str,
    replies: usize,
    habit: [u8; 3],
}

const ANN: Who = Who {
    name: "ann",
    replies: 320,
    habit: [5, 1, 4],
};
const BEN: Who = Who {
    name: "ben",
    replies: 320,
    habit: [1, 5, 2],
};

/// Monday 5 January 2026, midnight UTC: the first message.
fn start() -> Time {
    t("2026-01-05T00:00:00Z")
}

/// When the test runs: after every message settled.
fn now() -> Time {
    t("2028-09-01T00:00:00Z")
}

/// One message you sent, and the reply if one came.
struct Message {
    id: String,
    who: &'static str,
    at: Time,
    hour: u8,
    weekday: u8,
    load: f64,
    topic: usize,
    text: String,
    reply: Option<(String, Time, u8, String)>,
}

fn pick(rng: &mut Rng, shares: &[f64]) -> usize {
    let mut u = rng.unit();
    for (i, s) in shares.iter().enumerate() {
        if u < *s {
            return i;
        }
        u -= s;
    }
    shares.len() - 1
}

fn reply_text(topic: &str, i: usize, stance: u8) -> String {
    match stance {
        1 => format!("No. The {topic} item {i} is the wrong call, and I will not do it."),
        2 => format!("I doubt the {topic} item {i} works unless the numbers change first."),
        3 => format!("Before I answer on the {topic} item {i}: what is the deadline?"),
        4 => format!("Yes on the {topic} item {i}, if I get one more day."),
        _ => format!("Yes, I will take the {topic} item {i} today."),
    }
}

/// The world: a message every 50 hours or so, so the hour comes round and no message is
/// sent inside the two days the last one waits for its reply. Whether they reply depends
/// on the hour and their load; how soon on the hour; the stance on the topic.
fn world(people: &[Who]) -> Vec<Message> {
    let mut out = Vec::new();
    for (p, who) in people.iter().enumerate() {
        let mut rng = Rng::new(SEED, p as u64 + 1);
        let (mut replies, mut i) = (0, 0usize);
        while replies < who.replies {
            let jitter = (rng.unit() * 7_200.0) as i64;
            let at = start().plus(Span(i as i64 * 180_000 + p as i64 * 420 + jitter));
            let since = at.since(start()).0;
            let hour = ((since / 3_600) % 24) as u8;
            let weekday = ((since / 86_400) % 7) as u8;
            let load = rng.between(0.0, 30.0);
            let topic = pick(&mut rng, &[1.0 / 3.0; 3]);
            let day = (8..20).contains(&hour);
            let chance = (if day { 0.95 } else { 0.75 } - 0.004 * load).clamp(0.05, 0.95);
            let reply = rng.chance(chance).then(|| {
                replies += 1;
                let shares = if day {
                    [0.7, 0.25, 0.05]
                } else {
                    [0.1, 0.6, 0.3]
                };
                let after = [1_200, 6 * 3_600, 30 * 3_600][pick(&mut rng, &shares)];
                let stance = if rng.chance(0.85) {
                    who.habit[topic]
                } else {
                    1 + (rng.unit() * 5.0) as u8
                };
                (
                    format!("re-{}-{i:04}", who.name),
                    at.plus(Span(after)),
                    stance,
                    reply_text(TOPICS[topic], i, stance),
                )
            });
            out.push(Message {
                id: format!("msg-{}-{i:04}", who.name),
                who: who.name,
                at,
                hour,
                weekday,
                load,
                topic,
                text: format!("About the {} plan, item {i}: can you look?", TOPICS[topic]),
                reply,
            });
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Stored responses: the judge's, per reply, and the persona's, per card, message and seed

#[derive(Default)]
struct Stored {
    /// The stance the judge read in each reply.
    judged: BTreeMap<String, u8>,
    /// Each card's number, by its text.
    cards: Mutex<HashMap<String, usize>>,
    /// The stance a persona said, by card number, message and seed.
    persona: Mutex<HashMap<(usize, String, u64), u8>>,
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let len = text[from..].find(end)?;
    Some(&text[from..from + len])
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

struct Model(Arc<Stored>);

impl ModelPort for Model {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        let record = between(&call.prompt, "record=\"", "\"")
            .ok_or_else(|| ModelError("no record".into()))?;
        let text = if call.prompt.contains("Rubric people/stance") {
            let stance = self
                .0
                .judged
                .get(record)
                .ok_or_else(|| ModelError("no stored judgement".into()))?;
            format!("{{\"outcome\":\"{stance}\"}}")
        } else {
            let card = between(&call.prompt, "<item from=\"derived\">\n", "\n</item>")
                .ok_or_else(|| ModelError("no card".into()))?;
            let card = *self
                .0
                .cards
                .lock()
                .unwrap()
                .get(&unescape(card))
                .ok_or_else(|| ModelError("a card with no stored replies".into()))?;
            let stance = *self
                .0
                .persona
                .lock()
                .unwrap()
                .get(&(card, record.to_owned(), call.seed))
                .ok_or_else(|| ModelError("no stored persona reply".into()))?;
            format!("{{\"stance\":{stance}}}")
        };
        Ok(Reply {
            text,
            finish_reason: "end_turn".into(),
        })
    }
}

/// Store each card's persona replies for every reply case and seed: the card's stance on
/// the case's topic 80% of the time, otherwise any of the five.
fn store_persona(
    stored: &Stored,
    cards: &[(String, [u8; 3])],
    cases: &[Case],
    topics: &BTreeMap<String, usize>,
) {
    let mut book = stored.persona.lock().unwrap();
    for (k, (text, says)) in cards.iter().enumerate() {
        stored.cards.lock().unwrap().insert(text.clone(), k);
        for (n, case) in cases.iter().enumerate().filter(|(_, c)| c.replied()) {
            for seed in SEED..SEED + SAMPLES as u64 {
                let mut rng = Rng::new(seed, (k as u64) << 32 | n as u64);
                let stance = if rng.chance(0.8) {
                    says[topics[&case.id]]
                } else {
                    1 + (rng.unit() * 5.0) as u8
                };
                book.insert((k, case.id.clone(), seed), stance);
            }
        }
    }
}

fn settings() -> Settings {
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

fn gateway(db: Arc<Db>, stored: &Arc<Stored>) -> Gateway {
    let mut registry = Registry::default();
    judge::rubric::register(&mut registry, &[stance_rubric()]).unwrap();
    registry
        .add(Prompt {
            name: PERSONA.into(),
            version: 1,
            kind: Kind::Persona,
            tier: Tier::Small,
            max_tokens: 50,
            instructions: "Read the card about one person and a message sent to them. Say the \
                           stance their reply would take, from 1 (against) to 5 (for)."
                .into(),
        })
        .unwrap();
    registry.pin(PERSONA, 1).unwrap();
    let endpoints: BTreeMap<String, Arc<dyn Endpoint>> = [(
        "main".to_owned(),
        Arc::new(Port(Model(stored.clone()))) as Arc<dyn Endpoint>,
    )]
    .into();
    Gateway::with_endpoints(db, settings(), registry, endpoints).unwrap()
}

// ---------------------------------------------------------------------------
// Recording the world as the app does

fn event(id: &str, kind: &str, at: Time, who: &str, fields: &[(&str, f64)]) -> Event {
    Event {
        id: EventId::new(id),
        kind: EventType::new(kind),
        at,
        recorded_at: at,
        entities: vec![EntityId::new(who)],
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Value::Number(*v)))
            .collect(),
        content_key: None,
        supersedes: None,
        deleted: false,
        erased: false,
    }
}

/// Every message and reply in the observed log, in time order, with the mail source read
/// up to each; each exchange as an episode in memory; and the beliefs you state about
/// each person's stance by topic, before the first message.
fn record(db: &Db, people: &[Who], messages: &[Message]) {
    let memory = Memory::open(db).unwrap();
    let stated = start().plus(Span(-86_400));
    for who in people {
        for (k, topic) in TOPICS.iter().enumerate() {
            memory
                .state(
                    &Claim {
                        about: EntityId::new(who.name),
                        situation: format!("you ask about the {topic} plan"),
                        behaviour: DOES[usize::from(who.habit[k]) - 1].into(),
                    },
                    stated,
                )
                .unwrap();
        }
    }
    let mut events: Vec<Event> = Vec::new();
    for m in messages {
        let fields = [
            ("hour", f64::from(m.hour)),
            ("weekday", f64::from(m.weekday)),
            ("load", m.load),
        ];
        events.push(event(&m.id, "people/message", m.at, m.who, &fields));
        let mut lines = vec![Line {
            record: EventId::new(&m.id),
            source: SourceId::new("mail"),
            at: m.at,
            from: "me".into(),
            text: m.text.clone(),
        }];
        let mut stored_at = m.at;
        if let Some((id, at, _, text)) = &m.reply {
            events.push(event(id, "people/replied", *at, m.who, &[]));
            lines.push(Line {
                record: EventId::new(id),
                source: SourceId::new("mail"),
                at: *at,
                from: m.who.into(),
                text: text.clone(),
            });
            stored_at = *at;
        }
        let episode = Episode {
            id: format!("ep-{}", m.id),
            thread: format!("{}-{}", m.who, TOPICS[m.topic]),
            about: vec![EntityId::new(m.who)],
            lines,
            importance: 0.3,
        };
        memory.store_episode(&episode, stored_at).unwrap();
    }
    events.sort_by(|a, b| (a.recorded_at, &a.id).cmp(&(b.recorded_at, &b.id)));
    for (n, e) in events.into_iter().enumerate() {
        let cursor = Cursor {
            source: SourceId::new("mail"),
            position: n.to_string(),
            watermark: e.recorded_at,
        };
        db.append(
            LogId::Observed,
            e.recorded_at,
            &[Row::Event(e)],
            Some(&cursor),
        )
        .unwrap();
    }
}

/// Every observed event, as the kernel's observers read them now.
fn observed(db: &Db) -> Log {
    let events = db
        .read(LogId::Observed, &Cut { recorded_at: now() })
        .unwrap()
        .rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Event(e) => Some(e),
            _ => None,
        })
        .collect();
    Log {
        events,
        read_to: now(),
        now: now(),
    }
}

fn read(q: &QuestionTemplate, who: &str, at: Time, log: &Log) -> Reading {
    let question = q.fill(EntityId::new(who), at, Vec::new());
    kernel::api::Observer::read(&question.predicate_observer().expect("a predicate"), log)
}

/// The settled messages, as the fidelity test reads them: whether and how late a reply
/// came by the pack's predicates, and its stance as the judge settled it.
fn cases(db: &Db, messages: &[Message], stances: &BTreeMap<String, u8>) -> Vec<Case> {
    let pack = pack();
    let (within, after) = (
        template(&pack, "people/replies_within-v1"),
        template(&pack, "people/reply_after-v1"),
    );
    let log = observed(db);
    messages
        .iter()
        .map(|m| {
            let replied = matches!(
                read(&within, m.who, m.at, &log),
                Reading::Value { value: Value::Text(ref v), .. } if v == "yes"
            );
            let outcome = if replied {
                let Reading::Value {
                    value: Value::Number(hours),
                    ..
                } = read(&after, m.who, m.at, &log)
                else {
                    panic!("a reply has a delay");
                };
                let delay = if hours < 1.0 {
                    0
                } else if hours < 24.0 {
                    1
                } else {
                    2
                };
                Outcome::Reply {
                    delay: BUCKETS[delay].into(),
                    stance: stances[&m.id],
                }
            } else {
                Outcome::Silence
            };
            Case {
                id: m.id.clone(),
                person: EntityId::new(m.who),
                source: SourceId::new("mail"),
                at: m.at,
                known_at: m
                    .reply
                    .as_ref()
                    .map_or(m.at.plus(Span(2 * 86_400)), |r| r.1),
                hour: m.hour,
                weekday: m.weekday,
                load: m.load,
                text: m.text.clone(),
                outcome,
            }
        })
        .collect()
}

/// Forecast every message's stance, then settle: the judge reads each reply against the
/// rubric. Returns the stance it settled, by message.
fn settle_stances(db: &Arc<Db>, gateway: &Gateway, messages: &[Message]) -> BTreeMap<String, u8> {
    let memory = Memory::open(db).unwrap();
    let judge = Judge::new(gateway, db, &memory as &dyn Texts, vec![stance_rubric()]).unwrap();
    let stance = template(&pack(), "people/stance-v1");
    let mut order: Vec<&Message> = messages.iter().collect();
    order.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    let mut by_forecast: BTreeMap<String, String> = BTreeMap::new();
    let observers = judge.observers();
    // A backtest: each forecast is made as of its message and committed now, after the
    // fact, as the fidelity test reads past messages.
    for m in order {
        let f = forecast(&stance, m.who, m.at);
        let f = Forecast::new(f.question, f.frame, f.distribution, Origin::Backtest, now());
        commit(&**db, &f, &*observers).unwrap();
        by_forecast.insert(f.id.0.clone(), m.id.clone());
    }
    judge.settle(now(), &|_| Vec::new()).unwrap();
    db.read(LogId::Ledger, &Cut { recorded_at: now() })
        .unwrap()
        .rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Resolution(r) if r.by == SettledBy::Observer("people/stance".into()) => {
                match r.found {
                    Resolved::Value(Value::Text(s)) => {
                        Some((by_forecast[&r.forecast.0].clone(), s.parse().unwrap()))
                    }
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

/// Each person's card, built by the persona builder as of `frame(person)`, with this
/// many tokens of their words.
fn build_cards(db: &Db, people: &[Who], budget: usize, frame: impl Fn(&str) -> Time) -> Vec<Card> {
    let memory = Memory::open(db).unwrap();
    people
        .iter()
        .map(|who| {
            let p = memory
                .persona(&Situation {
                    person: EntityId::new(who.name),
                    text: "the budget, launch and hiring plans".into(),
                    frame: frame(who.name),
                    budget,
                    trust: BTreeMap::new(),
                })
                .unwrap();
            Card {
                person: EntityId::new(who.name),
                text: p.text(),
                label: p.label(&settings()),
                drawn_from: p
                    .drawn_from()
                    .into_iter()
                    .map(|(r, at)| (r.0, at))
                    .collect(),
            }
        })
        .collect()
}

fn run(cases: &[Case], cards: &[Card], gateway: &Gateway) -> Result<Report, Refused> {
    let persona = ByGateway {
        gateway,
        prompt: PERSONA.into(),
    };
    let buckets: Vec<String> = BUCKETS.iter().map(|b| b.to_string()).collect();
    fidelity::run(&Run {
        cases,
        cards,
        delay_buckets: &buckets,
        persona: &persona,
        seed: SEED,
        samples: SAMPLES,
        last_checked: None,
        now: now(),
    })
}

#[test]
fn the_fidelity_test_runs_on_the_people_pack_end_to_end() {
    let people = [ANN, BEN];
    let db = folder("fidelity");
    let messages = world(&people);
    let mut stored = Stored::default();
    for m in &messages {
        if let Some((id, _, stance, _)) = &m.reply {
            stored.judged.insert(id.clone(), *stance);
        }
    }
    let stored = Arc::new(stored);
    let gateway = gateway(db.clone(), &stored);
    record(&db, &people, &messages);

    // The judge settles every reply's stance, as the stored judgements read them.
    let stances = settle_stances(&db, &gateway, &messages);
    let replied = messages.iter().filter(|m| m.reply.is_some()).count();
    assert_eq!(stances.len(), replied);
    let cases = cases(&db, &messages, &stances);
    assert_eq!(cases.iter().filter(|c| c.replied()).count(), replied);

    // Each card is built as of its person's cut, with room for every line they wrote
    // before it: a builder that read past the cut would put records from the newest 20%
    // on the card, and the harness would refuse it.
    let cut = |who: &str| {
        Split::new(cases.iter().filter(|c| c.person.as_str() == who).collect())
            .unwrap()
            .check_from()
    };
    let cards = build_cards(&db, &people, ALL, cut);
    for (card, who) in cards.iter().zip(&people) {
        for (k, topic) in TOPICS.iter().enumerate() {
            let row = format!(
                "When you ask about the {topic} plan: {}",
                DOES[usize::from(who.habit[k]) - 1]
            );
            assert!(
                card.text.contains(&row),
                "{}'s card lacks {row:?}:\n{}",
                who.name,
                card.text
            );
        }
        assert!(
            card.drawn_from.iter().any(|(r, _)| r.starts_with("re-")),
            "{}",
            card.text
        );
    }
    let topics: BTreeMap<String, usize> =
        messages.iter().map(|m| (m.id.clone(), m.topic)).collect();
    let said: Vec<(String, [u8; 3])> = cards
        .iter()
        .zip(&people)
        .map(|(c, w)| (c.text.clone(), w.habit))
        .collect();
    store_persona(&stored, &said, &cases, &topics);

    let report = run(&cases, &cards, &gateway).expect("the harness runs");
    for who in &people {
        let f = report.get(&EntityId::new(who.name)).unwrap();
        assert_eq!(f.verdict, Verdict::Passed, "{}: {:#?}", who.name, f.numbers);
    }

    // A card built past the cut carries records from the newest 20%: the harness refuses
    // it.
    let late = build_cards(&db, &people[..1], ALL, |_| now());
    let mut leaky = cards.clone();
    leaky[0] = late[0].clone();
    assert!(matches!(
        run(&cases, &leaky, &gateway),
        Err(Refused::Leak { .. })
    ));
}
