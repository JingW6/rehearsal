//! Shared by the harness's tests: an invented world of people who reply to you, each
//! with a planted habit or none, their cards, and the persona replies stored for them.
//! None of this is crate code, and every name and text here is invented.
//!
//! Model replies replay stored responses. [`Book`] is the table of stored persona
//! replies, written once before a test runs: for each card, each message and each
//! seed of the run, the stance the persona said. The gateway reaches it through a model
//! port that only looks replies up in the table; a call it holds no reply for fails, as
//! a replay miss does. No test reaches a model.
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use evals::fidelity::{Case, Outcome};
use evals::persona::{ByGateway, Card, Evidence};
use gateway::{
    Dialect, Endpoint, EndpointSettings, Gateway, Kind, Label, Port, Price, Prompt, Registry,
    Settings, SourceSettings, Tier,
};
use kernel::api::{Call, ModelError, ModelPort, Reply};
use kernel::engine::Rng;
use kernel::nouns::{EntityId, EventId, SourceId, Span, Time};
use store::Db;

pub const SEED: u64 = 20_261_211;
/// Persona replies per case in these tests. The app's default is 20.
pub const SAMPLES: usize = 5;
pub const PROMPT: &str = "fidelity/stance";
pub const SOURCE: &str = "mail";
pub const BUCKETS: [&str; 3] = ["within_hour", "within_day", "later"];
pub const TOPICS: [&str; 3] = ["budget", "launch", "hiring"];

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

/// Monday 5 January 2026, midnight UTC: the first message in every world.
pub fn start() -> Time {
    t("2026-01-05T00:00:00Z")
}

/// When the tests run the harness: after every world's last message.
pub fn now() -> Time {
    t("2027-06-01T00:00:00Z")
}

pub fn days(n: i64) -> Span {
    Span(n * 86_400)
}

pub fn buckets() -> Vec<String> {
    BUCKETS.iter().map(|b| b.to_string()).collect()
}

// ---------------------------------------------------------------------------
// People

/// How a person's real stance comes about.
#[derive(Clone, Copy, Debug)]
pub enum Habit {
    /// The stance on each topic, kept 85% of the time; otherwise any of the five.
    Topic([u8; 3]),
    /// Drawn from these shares of 1 to 5 whatever the topic: no signal to find.
    Steady([f64; 5]),
}

/// One invented person: how many replies they give you, their habit, and what their
/// card says they do on each topic.
#[derive(Clone, Copy, Debug)]
pub struct Who {
    pub name: &'static str,
    pub replies: usize,
    pub habit: Habit,
    pub card: [u8; 3],
}

/// Agrees on budget, pushes back on launch dates, warm on hiring. Her card says so.
pub fn ann() -> Who {
    Who {
        name: "ann",
        replies: 340,
        habit: Habit::Topic([5, 1, 4]),
        card: [5, 1, 4],
    }
}

/// The other way round from Ann. His card says so.
pub fn ben() -> Who {
    Who {
        name: "ben",
        replies: 340,
        habit: Habit::Topic([1, 5, 2]),
        card: [1, 5, 2],
    }
}

/// No habit by topic: his stances come from one spread whatever is asked. His card
/// calls him steady and neutral.
pub fn cal() -> Who {
    Who {
        name: "cal",
        replies: 340,
        habit: Habit::Steady([0.1, 0.2, 0.4, 0.2, 0.1]),
        card: [3, 3, 3],
    }
}

/// Like Ann, with her own name and a chosen number of replies.
pub fn dee(replies: usize) -> Who {
    Who {
        name: "dee",
        replies,
        habit: Habit::Topic([4, 2, 5]),
        card: [4, 2, 5],
    }
}

pub fn card_text(name: &str, says: [u8; 3]) -> String {
    format!(
        "{name}: on budget asks, stance {} of 5; on launch dates, stance {} of 5; on hiring, \
         stance {} of 5.",
        says[0], says[1], says[2]
    )
}

// ---------------------------------------------------------------------------
// The world

/// Every case of every person, each person's card, and the topic of each case.
pub struct World {
    pub cases: Vec<Case>,
    pub cards: Vec<Card>,
    pub topics: BTreeMap<String, usize>,
}

impl World {
    pub fn cases_of(&self, name: &str) -> Vec<&Case> {
        self.cases
            .iter()
            .filter(|c| c.person.as_str() == name)
            .collect()
    }

    pub fn card_mut(&mut self, name: &str) -> &mut Card {
        self.cards
            .iter_mut()
            .find(|c| c.person.as_str() == name)
            .expect("a card for this person")
    }

    /// Give each named person the other's card.
    pub fn swap_cards(&mut self, a: &str, b: &str) {
        let i = self
            .cards
            .iter()
            .position(|c| c.person.as_str() == a)
            .unwrap();
        let j = self
            .cards
            .iter()
            .position(|c| c.person.as_str() == b)
            .unwrap();
        self.cards.swap(i, j);
        self.cards[i].person = EntityId::new(a);
        self.cards[j].person = EntityId::new(b);
    }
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

/// The world of these people. Each person's messages arrive every 15 hours or so, so the
/// hour of day comes round. Whether they reply depends on the hour and their load; how
/// soon depends on the hour; their stance depends on their habit.
pub fn world(people: &[Who]) -> World {
    let mut cases = Vec::new();
    let mut topics = BTreeMap::new();
    for (p, who) in people.iter().enumerate() {
        let mut rng = Rng::new(SEED, p as u64 + 1);
        let mut replies = 0;
        let mut i = 0;
        while replies < who.replies {
            let jitter = (rng.unit() * 7_200.0) as i64;
            let at = start().plus(Span(i * 54_000 + p as i64 * 420 + jitter));
            let since = at.since(start()).0;
            let hour = ((since / 3_600) % 24) as u8;
            let weekday = ((since / 86_400) % 7) as u8;
            let load = rng.between(0.0, 30.0);
            let topic = pick(&mut rng, &[1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0]);
            let day = (8..20).contains(&hour);
            let reply_chance = (if day { 0.92 } else { 0.35 } - 0.012 * load).clamp(0.05, 0.95);
            let id = format!("{}-{i:04}", who.name);
            let outcome = if rng.chance(reply_chance) {
                replies += 1;
                let shares = if day {
                    [0.7, 0.25, 0.05]
                } else {
                    [0.1, 0.6, 0.3]
                };
                let delay = BUCKETS[pick(&mut rng, &shares)].to_owned();
                let stance = match who.habit {
                    Habit::Topic(says) if rng.chance(0.85) => says[topic],
                    Habit::Topic(_) => 1 + (rng.unit() * 5.0) as u8,
                    Habit::Steady(shares) => 1 + pick(&mut rng, &shares) as u8,
                };
                Outcome::Reply { delay, stance }
            } else {
                Outcome::Silence
            };
            let known_at = at.plus(Span(match &outcome {
                Outcome::Silence => 2 * 86_400,
                Outcome::Reply { delay, .. } => match delay.as_str() {
                    "within_hour" => 1_200,
                    "within_day" => 6 * 3_600,
                    _ => 30 * 3_600,
                },
            }));
            topics.insert(id.clone(), topic);
            cases.push(Case {
                id: id.clone(),
                person: EntityId::new(who.name),
                source: SourceId::new(SOURCE),
                at,
                known_at,
                hour,
                weekday,
                load,
                text: format!("About the {} plan, item {i}: can you look?", TOPICS[topic]),
                outcome,
            });
            i += 1;
        }
    }
    let cards = people
        .iter()
        .map(|who| {
            let mine: Vec<&Case> = cases
                .iter()
                .filter(|c| c.person.as_str() == who.name)
                .take(5)
                .collect();
            Card {
                person: EntityId::new(who.name),
                text: card_text(who.name, who.card),
                label: Label::default(),
                recorded_at: start().plus(days(7)),
                drawn_from: mine
                    .iter()
                    .map(|c| Evidence {
                        record: EventId::new(&c.id),
                        at: c.at,
                        recorded_at: c.at.plus(Span(60)),
                    })
                    .collect(),
            }
        })
        .collect();
    World {
        cases,
        cards,
        topics,
    }
}

// ---------------------------------------------------------------------------
// Stored persona replies

/// The stored persona replies: for a card's text, a case and a seed, the stance said.
pub struct Book {
    replies: HashMap<(String, String, u64), u8>,
    /// Every call the model port answered or missed.
    asked: Mutex<Vec<Call>>,
}

impl Book {
    /// Store the replies of the persona each card describes, for every message in
    /// the world and every seed in `seeds`: the card's stance on the case's topic 80% of
    /// the time, otherwise any of the five.
    pub fn write(world: &World, cards: &[(String, [u8; 3])], seeds: Range<u64>) -> Book {
        let mut replies = HashMap::new();
        for (k, (text, says)) in cards.iter().enumerate() {
            for case in &world.cases {
                let topic = world.topics[&case.id];
                for seed in seeds.clone() {
                    let mut rng = Rng::new(seed, (k as u64) << 32 | case_number(&case.id));
                    let stance = if rng.chance(0.8) {
                        says[topic]
                    } else {
                        1 + (rng.unit() * 5.0) as u8
                    };
                    replies.insert((text.clone(), case.id.clone(), seed), stance);
                }
            }
        }
        Book {
            replies,
            asked: Mutex::new(Vec::new()),
        }
    }

    /// The replies stored for these people's cards on these seeds.
    pub fn for_people(world: &World, people: &[Who], seeds: Range<u64>) -> Book {
        let cards: Vec<(String, [u8; 3])> = people
            .iter()
            .map(|w| (card_text(w.name, w.card), w.card))
            .collect();
        Book::write(world, &cards, seeds)
    }

    pub fn asked(&self) -> Vec<Call> {
        self.asked.lock().unwrap().clone()
    }
}

fn case_number(id: &str) -> u64 {
    let (who, n) = id.rsplit_once('-').unwrap();
    let w = who
        .bytes()
        .fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(b)));
    (w & 0xffff) << 16 | n.parse::<u64>().unwrap()
}

/// The text between `start` and `end` in `text`, after the first `start`.
fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let from = text.find(start)? + start.len();
    let len = text[from..].find(end)?;
    Some(&text[from..from + len])
}

/// The model port the gateway calls: it reads which card and which case a persona call
/// carries from the written prompt, and answers with the stored reply, or fails.
pub struct Stored(pub Arc<Book>);

impl ModelPort for Stored {
    fn call(&self, call: &Call) -> Result<Reply, ModelError> {
        let card = between(&call.prompt, "<item from=\"derived\">\n", "\n</item>")
            .ok_or_else(|| ModelError("no card in the prompt".into()))?;
        let case = between(&call.prompt, "record=\"", "\"")
            .ok_or_else(|| ModelError("no message in the prompt".into()))?;
        self.0.asked.lock().unwrap().push(call.clone());
        let stance = self
            .0
            .replies
            .get(&(card.to_owned(), case.to_owned(), call.seed))
            .ok_or_else(|| ModelError("no stored reply for this call".into()))?;
        Ok(Reply {
            text: format!("{{\"stance\":{stance}}}"),
            finish_reason: "end_turn".into(),
        })
    }
}

// ---------------------------------------------------------------------------
// The gateway

/// A new, empty folder under the target's scratch space, unique to this process and call.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("evals")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

pub fn registry() -> Registry {
    let mut r = Registry::default();
    r.add(Prompt {
        name: PROMPT.into(),
        version: 1,
        kind: Kind::Persona,
        tier: Tier::Small,
        max_tokens: 50,
        instructions: "Read the card about one person and a message sent to them. Say the \
                       stance their reply would take, from 1 (against) to 5 (for)."
            .into(),
    })
    .unwrap();
    r.pin(PROMPT, 1).unwrap();
    r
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
            SourceId::new(SOURCE),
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

/// The gateway over a new data folder, its one endpoint the stored replies.
pub fn gateway(book: &Arc<Book>) -> Gateway {
    let db = Arc::new(Db::create(&scratch("gateway")).expect("a new data folder"));
    gateway_on(db, book, registry())
}

pub fn gateway_on(db: Arc<Db>, book: &Arc<Book>, prompts: Registry) -> Gateway {
    let endpoints: BTreeMap<String, Arc<dyn Endpoint>> = [(
        "main".to_owned(),
        Arc::new(Port(Stored(book.clone()))) as Arc<dyn Endpoint>,
    )]
    .into();
    Gateway::with_endpoints(db, settings(), prompts, endpoints).expect("the gateway opens")
}

pub fn persona(gateway: &Gateway) -> ByGateway<'_> {
    ByGateway {
        gateway,
        prompt: PROMPT.into(),
    }
}
