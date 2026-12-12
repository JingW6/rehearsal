//! The voice form (package 4.1, Build 1; design §03 "Form", §05 "How the engine plays one
//! run"): a language model, through the gateway, for what an entity says. The model says
//! what they say and names one action from a closed set; a game master in code decides
//! what that changes. The model never sets a time, a number or a field.
//!
//! - The closed set is the behaviour's `emits`, and `nothing`. Silence is always open and
//!   is the usual result.
//! - The game master puts the chosen event on the clock `delay` after its trigger (in
//!   `unit`, 0 unless given), for the speaking entity alone, with no fields. A reply that
//!   names an action outside the set is a failed call: output is never repaired.
//! - The prompt holds only what the entity could know (Done when 4): the card the run set
//!   gives it (its own words, as of the frame), and the events its view holds, which the
//!   kernel limits to those that name it or that a relation carries to it, with the text
//!   of each one the run set holds. Text from records goes in as untrusted content.
//! - Variety comes from the run's seed (Build 7): each call draws a wording, a model tier
//!   and its own seed. Temperature is never set; the gateway's call has no such field.
//!
//! The form reaches the model through a [`Channel`] that a run set opens for one thread
//! with [`within`]. A behaviour built with no channel does not build, so a caller with no
//! model, such as the shadow forecaster, gets an error and never a silent voice. That is
//! also why voice is not among [`crate::shipped`]: [`forms`] adds it for run sets.
//!
//! A call that fails, is refused or names an action outside the set marks the run with a
//! [`Fault`]; the run set retries the run once on its seed and then counts it in a
//! visible "failed" share. A call refused for budget marks it [`Fault::NeedsBudget`], and
//! the run set pauses.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use gateway::{
    Content, Gateway, Kind as PromptKind, Label, Outcome, Prompt, Refusal, Registry, RegistryError,
    Request, Tier,
};
use kernel::api::Behaviour;
use kernel::engine::{Declared, Forms, Rng, View};
use kernel::nouns::{EntityId, Event, EventId, EventType, Time, Value};
use kernel::schema::{BehaviourDef, Grounding};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::spec::{Args, Built, Governs, Kind, Param, React, Spec, UNITS, after};

/// The voice form: what an entity says, and which of its declared events it causes, if
/// any, `delay` after the event it reacts to.
pub static VOICE: Spec = Spec {
    form: "voice",
    version: "1",
    grounding: Grounding::Voice,
    governs: Governs::Event,
    params: &[
        Param::new("delay", Kind::Time),
        Param::new("unit", Kind::Word(UNITS)),
    ],
    per_attribute: None,
    reads_governed: false,
};

/// The action that changes nothing. Always open.
pub const NOTHING: &str = "nothing";

/// Wordings of the voice prompt. A run set draws from the first [`NORMAL_WORDINGS`], or
/// from all of them when it samples wider.
pub const WORDINGS: usize = 4;
pub const NORMAL_WORDINGS: usize = 2;

/// The tiers a run set draws a model from: one normally, a second when it samples wider.
pub const NORMAL_TIERS: &[Tier] = &[Tier::Small];
pub const WIDER_TIERS: &[Tier] = &[Tier::Small, Tier::Mid];

/// Output tokens a voice reply may use.
const MAX_TOKENS: u32 = 400;

const INSTRUCTIONS: [&str; WORDINGS] = [
    "You voice one person or group in a simulation of what may happen next. The first item \
     lists who they are and the actions open to them. Then come their own past words and \
     the events that have reached them, and last the event they are reacting to now. Say \
     what they say next, in their own voice, and name the one action they take. Taking no \
     action is open to them and is often what happens. Do not describe their character. \
     `says` is their words, empty if they stay silent. `does` is exactly one of the listed \
     actions.",
    "Speak for one participant in a simulated situation. Use only what the items below \
     show they know: who they are and what they may do (the first item), what they wrote \
     before, what has reached them, and the event in front of them now. Write what they \
     would say in reply, in their voice, and choose one listed action. Silence and no \
     action are allowed and common. Never describe personality. Put their words in \
     `says`, empty for silence, and the chosen action, written exactly as listed, in \
     `does`.",
    "This is one step of a simulation. An entity has just met an event. The first item \
     names the entity and the actions it may take; the rest is what it can know: its own \
     earlier words and the events that reached it. Give its next words in its own voice \
     and the single action it takes, which may be to do nothing; doing nothing is \
     frequent. Leave out any judgement of character. `says` holds the words, or is empty. \
     `does` holds one action exactly as listed.",
    "Play one party in a rehearsal of what could happen. You see only what that party \
     sees: the first item says who they are and lists their possible actions, then come \
     their past words, the events they have been told of, and the event they are \
     answering. Reply with what they would say and which one action they take. Often they \
     take none. Do not characterise them. `says`: their words, or empty if silent. \
     `does`: exactly one listed action.",
];

/// The name of the voice prompt for a wording (0-based) and a tier.
pub fn prompt_name(wording: usize, tier: Tier) -> String {
    match tier {
        Tier::Small => format!("forms/voice-{}", wording + 1),
        other => format!("forms/voice-{}-{}", wording + 1, other.name()),
    }
}

/// Every voice prompt: each wording at each tier a run set may draw.
pub fn prompts() -> Vec<Prompt> {
    let mut out = Vec::new();
    for tier in WIDER_TIERS {
        for (w, text) in INSTRUCTIONS.iter().enumerate() {
            out.push(Prompt {
                name: prompt_name(w, *tier),
                version: 1,
                kind: PromptKind::Persona,
                tier: *tier,
                max_tokens: MAX_TOKENS,
                instructions: (*text).to_owned(),
            });
        }
    }
    out
}

/// Register every voice prompt and pin it.
pub fn register(registry: &mut Registry) -> Result<(), RegistryError> {
    for p in prompts() {
        let (name, version) = (p.name.clone(), p.version);
        registry.add(p)?;
        registry.pin(&name, version)?;
    }
    Ok(())
}

/// The shipped forms with voice added: what a run set builds behaviours from.
pub fn forms() -> Forms {
    let mut forms = crate::all();
    forms.add(VOICE.form, make);
    forms
}

/// What a voice reply must be.
#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    /// What they say, in their own voice. Empty when they say nothing.
    pub says: String,
    /// Exactly one of the actions open to them, as listed, or "nothing".
    pub does: String,
}

/// Why a run's voice could not speak.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A call failed, was refused, or named an action outside its set: why, with no
    /// prompt or reply text.
    Failed(String),
    /// What the call may cost is more than is left. The job pauses.
    NeedsBudget(String),
}

/// One thing an entity said in a run. Its words are not kept here: they stay in the
/// gateway's cache under `key`, so a replay reads what the run read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub entity: EntityId,
    /// The event they reacted to, and when.
    pub trigger: EventType,
    pub at: Time,
    /// The action the game master took from the reply: an event type, or "nothing".
    pub does: String,
    /// When that event was put on the clock; none for "nothing".
    pub event_at: Option<Time>,
    /// The cache key of the reply.
    pub key: String,
    /// The prompt, as `name@version`, and the model that answered.
    pub prompt: String,
    pub model: String,
    /// Read from the cache, with no call.
    pub cached: bool,
    /// The records whose text the prompt carried.
    pub cites: Vec<EventId>,
}

/// What a run's voices did: what they said, and the first fault, if any.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spoken {
    pub said: Vec<Said>,
    pub fault: Option<Fault>,
}

/// An entity's card for a run set: the content its prompt carries about it, and the
/// records that content was drawn from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub contents: Vec<Content>,
    pub cites: Vec<EventId>,
}

/// Words said earlier in the run, kept for the prompts of those the event reaches.
#[derive(Clone, Debug)]
struct Heard {
    kind: EventType,
    at: Time,
    speaker: EntityId,
    text: String,
    label: Label,
}

#[derive(Default)]
struct RunState {
    spoken: Spoken,
    heard: Vec<Heard>,
}

/// What voice behaviours speak through during one run set: the gateway, how it samples,
/// the cards and record texts it may show, and what the current run has said.
pub struct Channel {
    gateway: Arc<Gateway>,
    replay: bool,
    wordings: usize,
    tiers: Vec<Tier>,
    cards: BTreeMap<EntityId, Card>,
    texts: BTreeMap<EventId, Content>,
    run: Mutex<RunState>,
}

impl Channel {
    /// A channel that calls the gateway, with normal sampling.
    pub fn new(gateway: Arc<Gateway>) -> Channel {
        Channel {
            gateway,
            replay: false,
            wordings: NORMAL_WORDINGS,
            tiers: NORMAL_TIERS.to_vec(),
            cards: BTreeMap::new(),
            texts: BTreeMap::new(),
            run: Mutex::new(RunState::default()),
        }
    }

    /// Read every reply from the cache and never reach an endpoint.
    pub fn replaying(mut self) -> Channel {
        self.replay = true;
        self
    }

    /// Draw from `wordings` wordings and these model tiers.
    pub fn sampling(mut self, wordings: usize, tiers: &[Tier]) -> Channel {
        self.wordings = wordings.clamp(1, WORDINGS);
        if !tiers.is_empty() {
            self.tiers = tiers.to_vec();
        }
        self
    }

    pub fn card(mut self, entity: EntityId, card: Card) -> Channel {
        self.cards.insert(entity, card);
        self
    }

    /// The text of a record, for the prompts of those it reaches.
    pub fn text(mut self, record: EventId, content: Content) -> Channel {
        self.texts.insert(record, content);
        self
    }

    pub fn gateway(&self) -> &Gateway {
        &self.gateway
    }

    /// Start a run: nothing said yet.
    pub fn begin(&self) {
        *self.state() = RunState::default();
    }

    /// End a run: what its voices said, and the first fault.
    pub fn end(&self) -> Spoken {
        std::mem::take(&mut *self.state()).spoken
    }

    fn state(&self) -> std::sync::MutexGuard<'_, RunState> {
        self.run.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn faulted(&self) -> bool {
        self.state().spoken.fault.is_some()
    }

    fn fault(&self, fault: Fault) {
        self.state().spoken.fault.get_or_insert(fault);
    }
}

thread_local! {
    static CHANNEL: RefCell<Option<Arc<Channel>>> = const { RefCell::new(None) };
}

/// Run `f` with `channel` open to the voice behaviours built on this thread. Build and
/// play the run inside it, on this thread.
pub fn within<T>(channel: &Arc<Channel>, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<Arc<Channel>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let before = self.0.take();
            CHANNEL.with(|c| *c.borrow_mut() = before);
        }
    }
    let before = CHANNEL.with(|c| c.borrow_mut().replace(channel.clone()));
    let _restore = Restore(before);
    f()
}

/// Build a voice behaviour. It needs a channel open on this thread.
pub(crate) fn make(
    def: &BehaviourDef,
    params: &BTreeMap<String, Value>,
) -> Result<Box<dyn Behaviour>, String> {
    VOICE.check(def, params)?;
    let channel = CHANNEL.with(|c| c.borrow().clone()).ok_or(
        "the voice form needs a model, and none is open here: voice runs only inside a run \
         set given a model endpoint",
    )?;
    let a = Args(params);
    let delay = match a.operand("delay") {
        None => 0.0,
        Some(crate::spec::Operand::Number(n)) => n,
        Some(_) => return Err("`delay` of the voice form is a number".into()),
    };
    let mut actions: Vec<EventType> = def.emits.clone();
    actions.sort();
    actions.dedup();
    Ok(Box::new(Built {
        declared: Declared::from_def(def),
        form: Voice {
            channel,
            actions,
            delay,
            unit_seconds: a.unit_seconds(),
        },
    }))
}

struct Voice {
    channel: Arc<Channel>,
    actions: Vec<EventType>,
    delay: f64,
    unit_seconds: f64,
}

/// A line naming an event: when, what, and who it names.
fn line(e: &Event) -> String {
    let who: Vec<&str> = e.entities.iter().map(|x| x.as_str()).collect();
    format!("{}: {} ({})", e.at, e.kind, who.join(", "))
}

impl Voice {
    /// What the prompt carries: who they are and what they may do; their card; each event
    /// their view holds, with its text where it has one; and the event in front of them.
    fn contents(&self, view: &View, trigger: &Event) -> (Vec<Content>, Vec<EventId>) {
        let ch = &self.channel;
        let mut open: Vec<&str> = self.actions.iter().map(|a| a.as_str()).collect();
        open.push(NOTHING);
        let mut out = vec![Content::own(format!(
            "They are {}, one {}. It is {}. The actions open to them: {}.",
            view.entity,
            view.kind,
            trigger.at,
            open.join(", ")
        ))];
        let mut cites = Vec::new();
        if let Some(card) = ch.cards.get(&view.entity) {
            out.extend(card.contents.iter().cloned());
            cites.extend(card.cites.iter().cloned());
        }
        let heard = ch.state().heard.clone();
        let said_with = |e: &Event| {
            heard
                .iter()
                .filter(|h| h.kind == e.kind && h.at == e.at && e.touches(&h.speaker))
                .map(|h| Content::derived(format!("{} said: {}", h.speaker, h.text), &h.label))
                .collect::<Vec<_>>()
        };
        out.push(Content::own("What has reached them, oldest first:"));
        for e in view.events.iter().filter(|e| *e != trigger) {
            out.push(Content::own(line(e)));
            if let Some(text) = ch.texts.get(&e.id) {
                out.push(text.clone());
                cites.push(e.id.clone());
            }
            out.extend(said_with(e));
        }
        out.push(Content::own(format!("Now: {}", line(trigger))));
        if let Some(text) = ch.texts.get(&trigger.id) {
            out.push(text.clone());
            cites.push(trigger.id.clone());
        }
        out.extend(said_with(trigger));
        cites.sort();
        cites.dedup();
        (out, cites)
    }
}

impl React for Voice {
    fn react(&self, view: &View, trigger: &Event, rng: &mut Rng) -> Vec<Event> {
        let ch = &self.channel;
        // Three draws, always, in this order: the wording, the model, the call's seed.
        let wording = (rng.next_u64() % ch.wordings as u64) as usize;
        let tier = ch.tiers[(rng.next_u64() % ch.tiers.len() as u64) as usize];
        let seed = rng.next_u64();
        if ch.faulted() {
            return Vec::new();
        }
        let (contents, cites) = self.contents(view, trigger);
        let mut request = Request::new(prompt_name(wording, tier), seed);
        request.content = contents;
        let asked = if ch.replay {
            ch.gateway.replay::<Reply>(&request)
        } else {
            ch.gateway.call::<Reply>(&request)
        };
        let answer = match asked {
            Ok(answer) => answer,
            Err(Refusal::NeedsBudget { needed, left }) => {
                ch.fault(Fault::NeedsBudget(format!(
                    "a voice call may cost {needed} and {left} is left"
                )));
                return Vec::new();
            }
            Err(refused) => {
                ch.fault(Fault::Failed(format!("refused: {refused}")));
                return Vec::new();
            }
        };
        let reply = match answer.outcome {
            Outcome::Value(reply) => reply,
            Outcome::Failed(failures) => {
                let why: Vec<String> = failures.iter().map(ToString::to_string).collect();
                ch.fault(Fault::Failed(why.join("; ")));
                return Vec::new();
            }
        };
        // The game master: the reply names an action; code decides what it changes.
        let chosen = self.actions.iter().find(|a| a.as_str() == reply.does);
        if chosen.is_none() && reply.does != NOTHING {
            ch.fault(Fault::Failed(
                "the reply names an action that is not open to them".into(),
            ));
            return Vec::new();
        }
        let event = chosen.map(|kind| {
            Event::draft(
                kind.as_str(),
                after(trigger.at, self.delay, self.unit_seconds),
                vec![view.entity.clone()],
                BTreeMap::new(),
            )
        });
        let mut state = ch.state();
        state.spoken.said.push(Said {
            entity: view.entity.clone(),
            trigger: trigger.kind.clone(),
            at: trigger.at,
            does: reply.does.clone(),
            event_at: event.as_ref().map(|e| e.at),
            key: answer.key.clone(),
            prompt: ch
                .gateway
                .registry()
                .pinned(&request.prompt)
                .map_or_else(|| request.prompt.clone(), Prompt::id),
            model: answer.model.clone(),
            cached: answer.cached,
            cites,
        });
        if let Some(e) = &event
            && !reply.says.trim().is_empty()
        {
            state.heard.push(Heard {
                kind: e.kind.clone(),
                at: e.at,
                speaker: view.entity.clone(),
                text: reply.says.clone(),
                label: answer.label.clone(),
            });
        }
        event.into_iter().collect()
    }
}
