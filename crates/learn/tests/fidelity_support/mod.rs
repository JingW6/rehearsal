//! Shared by the fidelity gate's tests: an invented world of people who reply to you,
//! each with a planted habit or none, their cards, the persona replies stored for them,
//! and inputs that hand all of it to the gate's job. None of this is crate code, and
//! every name and text here is invented.
//!
//! The world and the stored replies follow package 2.3's own test fixtures. Model replies
//! replay stored responses: [`Book`] is the table of stored persona replies, written once
//! before a test runs, for each card, each reply case and each seed. The gateway reaches
//! it through a model port that only looks replies up in the table; a call it holds no
//! reply for fails, as a replay miss does. No test reaches a model.
#![allow(dead_code)]

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use evals::fidelity::{Case, Outcome};
use evals::persona::{Ask, ByGateway, Card, Evidence, Persona};
use gateway::{
    Dialect, Endpoint, EndpointSettings, Gateway, Kind, Label, Port, Price, Prompt, Registry,
    Settings, SourceSettings, Tier,
};
use kernel::api::{Call, ModelError, ModelPort, Reply};
use kernel::engine::Rng;
use kernel::nouns::{EntityId, EventId, SourceId, Span, Time};
use learn::fidelity::{Dates, Inputs, Setup};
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

/// When the first check runs: after the last message of the smaller worlds.
pub fn t0() -> Time {
    t("2027-06-01T00:00:00Z")
}

pub fn days(n: i64) -> Span {
    Span(n * 86_400)
}

pub fn e(name: &str) -> EntityId {
    EntityId::new(name)
}

/// The set-up with prompt set `p`, on one model.
pub fn prompts(p: &str) -> Setup {
    Setup {
        model: "small-model".into(),
        prompts: p.into(),
    }
}

/// The set-up on model `m`, with one prompt set.
pub fn model(m: &str) -> Setup {
    Setup {
        model: m.into(),
        prompts: "set-a".into(),
    }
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
pub fn ann(replies: usize) -> Who {
    Who {
        name: "ann",
        replies,
        habit: Habit::Topic([5, 1, 4]),
        card: [5, 1, 4],
    }
}

/// The other way round from Ann. His card says so.
pub fn ben(replies: usize) -> Who {
    Who {
        name: "ben",
        replies,
        habit: Habit::Topic([1, 5, 2]),
        card: [1, 5, 2],
    }
}

/// No habit by topic: his stances come from one spread whatever is asked. His card
/// calls him steady and neutral.
pub fn cal(replies: usize) -> Who {
    Who {
        name: "cal",
        replies,
        habit: Habit::Steady([0.1, 0.2, 0.4, 0.2, 0.1]),
        card: [3, 3, 3],
    }
}

/// Like Ann, with her own name and habit.
pub fn dee(replies: usize) -> Who {
    Who {
        name: "dee",
        replies,
        habit: Habit::Topic([4, 2, 5]),
        card: [4, 2, 5],
    }
}

/// Someone with a name and a number of replies, and no signal.
pub fn someone(name: &'static str, replies: usize) -> Who {
    Who {
        name,
        replies,
        habit: Habit::Steady([0.2; 5]),
        card: [3, 3, 3],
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

/// Every case of every person, and the topic of each case. A person with more replies
/// has every case a person with fewer has, and more after them: a later import.
#[derive(Clone)]
pub struct World {
    pub cases: Vec<Case>,
    pub topics: BTreeMap<String, usize>,
}

impl World {
    pub fn cases_of(&self, name: &str) -> Vec<&Case> {
        self.cases
            .iter()
            .filter(|c| c.person.as_str() == name)
            .collect()
    }

    /// The dates of each settled case, as the gate's job reads them before a check.
    pub fn dates(&self) -> Vec<Dates> {
        self.cases
            .iter()
            .map(|c| Dates {
                id: c.id.clone(),
                person: c.person.clone(),
                at: c.at,
                known_at: c.known_at,
                replied: c.replied(),
            })
            .collect()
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
/// soon depends on the hour; their stance depends on their habit. Each person's draws
/// come from their own stream, keyed by name, so one person's history does not depend on
/// who else is in the world.
pub fn world(people: &[Who]) -> World {
    let mut cases = Vec::new();
    let mut topics = BTreeMap::new();
    for who in people {
        let stream = who
            .name
            .bytes()
            .fold(7u64, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(b)));
        let offset = (stream % 600) as i64;
        let mut rng = Rng::new(SEED, stream);
        let mut replies = 0;
        let mut i = 0;
        while replies < who.replies {
            let jitter = (rng.unit() * 7_200.0) as i64;
            let at = start().plus(Span(i * 54_000 + offset + jitter));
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
    World { cases, topics }
}

// ---------------------------------------------------------------------------
// Stored persona replies

/// The stored persona replies: for a card's text, a case and a seed, the stance said.
pub struct Book {
    replies: HashMap<(String, String, u64), u8>,
    /// Every call the model port answered or missed, by the case it was about.
    pub asked: Mutex<Vec<String>>,
}

impl Book {
    /// Store the replies of the persona each person's card describes, for every message
    /// in the world and every seed of a run: the card's stance on the message's topic
    /// 80% of the time, otherwise any of the five.
    pub fn for_people(world: &World, people: &[Who]) -> Book {
        let mut replies = HashMap::new();
        for (k, who) in people.iter().enumerate() {
            let text = card_text(who.name, who.card);
            for case in &world.cases {
                let topic = world.topics[&case.id];
                for seed in SEED..SEED + SAMPLES as u64 {
                    let mut rng = Rng::new(seed, (k as u64) << 32 | case_number(&case.id));
                    let stance = if rng.chance(0.8) {
                        who.card[topic]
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

    pub fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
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
        self.0.asked.lock().unwrap().push(case.to_owned());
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
// Data folders and the gateway

/// A new, empty folder under the target's scratch space, unique to this process and call.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("learn-fidelity")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A new data folder.
pub fn folder(name: &str) -> (PathBuf, Arc<Db>) {
    let root = scratch(name);
    let db = Db::create(&root).expect("a new data folder");
    (root, Arc::new(db))
}

/// The same data folder opened again, as a server does when it starts: every job that
/// was in flight goes back in the queue.
pub fn restart(root: &Path) -> Arc<Db> {
    let db = Db::open(root).expect("the data folder opens again");
    schedule::JobTable::new(&db).resume().unwrap();
    Arc::new(db)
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
        budget: 1_000.0,
        check_every: None,
    }
}

/// The gateway over a data folder of its own, its one endpoint the stored replies.
pub fn gateway(book: &Arc<Book>) -> Gateway {
    let db = Arc::new(Db::create(&scratch("gateway")).expect("a new data folder"));
    let endpoints: BTreeMap<String, Arc<dyn Endpoint>> = [(
        "main".to_owned(),
        Arc::new(Port(Stored(book.clone()))) as Arc<dyn Endpoint>,
    )]
    .into();
    Gateway::with_endpoints(db, settings(), registry(), endpoints).expect("the gateway opens")
}

// ---------------------------------------------------------------------------
// What the gate's job is handed

/// Called once, at the next persona call or the next load of answers.
pub type Hook = Box<dyn FnOnce() + Send>;

/// The inputs a test hands the gate's job: the world as imported so far, the people's
/// cards, the persona replaying stored replies, and the set-up predictions are made with.
pub struct Fixture {
    pub people: Vec<Who>,
    pub world: Mutex<World>,
    pub book: Arc<Book>,
    pub gateway: Gateway,
    pub setup: Arc<Mutex<Option<Setup>>>,
    /// How many times the answers were loaded.
    pub loads: AtomicUsize,
    /// Every persona call fails, as an endpoint that is down does.
    pub down: std::sync::atomic::AtomicBool,
    /// Run at the next persona call: a set-up change mid-check, a crash, a look at the
    /// job table.
    pub at_persona: Mutex<Option<Hook>>,
    /// Run at the next load of answers.
    pub at_load: Mutex<Option<Hook>>,
    /// Run at the next card built: by then every check the job will claim was found
    /// eligible.
    pub at_card: Mutex<Option<Hook>>,
    /// The person whose card version is recorded only at the cut asked for: too late.
    pub late_card: Mutex<Option<&'static str>>,
}

impl Fixture {
    /// These people, imported up to `now` as `now_people` says, with stored replies for
    /// every case the largest of their worlds will hold.
    pub fn new(now_people: &[Who], most: &[Who], setup: Setup) -> Fixture {
        let book = Arc::new(Book::for_people(&world(most), most));
        Fixture {
            people: most.to_vec(),
            world: Mutex::new(world(now_people)),
            gateway: gateway(&book),
            book,
            setup: Arc::new(Mutex::new(Some(setup))),
            loads: AtomicUsize::new(0),
            down: std::sync::atomic::AtomicBool::new(false),
            at_persona: Mutex::new(None),
            at_load: Mutex::new(None),
            at_card: Mutex::new(None),
            late_card: Mutex::new(None),
        }
    }

    /// The set-up predictions are made with now.
    pub fn current(&self) -> Setup {
        self.setup.lock().unwrap().clone().expect("a set-up")
    }

    /// An import: the world is now these people's.
    pub fn import(&self, people: &[Who]) {
        *self.world.lock().unwrap() = world(people);
    }

    /// The model or prompt changes.
    pub fn set(&self, setup: Setup) {
        *self.setup.lock().unwrap() = Some(setup);
    }

    pub fn at_persona(&self, hook: impl FnOnce() + Send + 'static) {
        *self.at_persona.lock().unwrap() = Some(Box::new(hook));
    }

    pub fn at_load(&self, hook: impl FnOnce() + Send + 'static) {
        *self.at_load.lock().unwrap() = Some(Box::new(hook));
    }

    pub fn at_card(&self, hook: impl FnOnce() + Send + 'static) {
        *self.at_card.lock().unwrap() = Some(Box::new(hook));
    }

    pub fn loads(&self) -> usize {
        self.loads.load(Ordering::SeqCst)
    }
}

impl Persona for Fixture {
    fn stances(&self, asks: &[Ask]) -> Result<Vec<Option<u8>>, String> {
        let hook = self.at_persona.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        if self.down.load(Ordering::SeqCst) {
            return Err("the endpoint is down".into());
        }
        ByGateway {
            gateway: &self.gateway,
            prompt: PROMPT.into(),
        }
        .stances(asks)
    }
}

impl Inputs for Fixture {
    fn setup(&self) -> Option<Setup> {
        self.setup.lock().unwrap().clone()
    }

    fn dates(&self, _now: Time) -> Result<Vec<Dates>, String> {
        Ok(self.world.lock().unwrap().dates())
    }

    fn cases(&self, _now: Time) -> Result<Vec<Case>, String> {
        let hook = self.at_load.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        self.loads.fetch_add(1, Ordering::SeqCst);
        Ok(self.world.lock().unwrap().cases.clone())
    }

    fn card(&self, person: &EntityId, frame: Time) -> Result<Option<Card>, String> {
        let hook = self.at_card.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        let Some(who) = self.people.iter().find(|w| w.name == person.as_str()) else {
            return Ok(None);
        };
        let world = self.world.lock().unwrap();
        let drawn_from = world
            .cases_of(who.name)
            .into_iter()
            .filter(|c| c.at < frame)
            .take(5)
            .map(|c| Evidence {
                record: EventId::new(&c.id),
                at: c.at,
                recorded_at: c.at.plus(Span(60)),
            })
            .collect();
        Ok(Some(Card {
            person: person.clone(),
            text: card_text(who.name, who.card),
            label: Label::default(),
            recorded_at: if *self.late_card.lock().unwrap() == Some(who.name) {
                frame
            } else {
                start().plus(days(7))
            },
            drawn_from,
        }))
    }

    fn persona(&self) -> &dyn Persona {
        self
    }

    fn delay_buckets(&self) -> Vec<String> {
        BUCKETS.iter().map(|b| b.to_string()).collect()
    }

    fn seed(&self) -> u64 {
        SEED
    }

    fn samples(&self) -> usize {
        SAMPLES
    }
}
