//! The persona the fidelity test asks: a person's card and a message you sent them, and
//! the stance out of five their reply would take.
//!
//! The harness checks the version of each card and both dates of every record it
//! used. Only its text and label reach the predictor. [`ByGateway`] asks through the
//! gateway, so the persona prompt is pinned, carries no tools, and a backtest replays
//! from the cache.

use gateway::{Answer, Content, Gateway, Label, Outcome, Request};
use kernel::nouns::{EntityId, SourceId, Time};
pub use memory::card::Evidence;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::split::Dated;

impl Dated for Evidence {
    fn key(&self) -> &str {
        self.record.as_str()
    }
    fn at(&self) -> Time {
        self.at
    }
    fn known_at(&self) -> Time {
        self.recorded_at
    }
}

/// A person's card, as the fidelity test reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub person: EntityId,
    pub text: String,
    /// The rule and sources of the records the text was derived from, so that a card
    /// drawn from work data goes only where work data may.
    pub label: Label,
    /// When this version was available, independently of the dates of its inputs.
    pub recorded_at: Time,
    pub drawn_from: Vec<Evidence>,
}

impl Card {
    /// A replayed persona is a snapshot as of its frame. Even with only old
    /// quotes, a later snapshot may include newer beliefs or retrieval choices.
    pub fn from_persona(p: memory::persona::Persona, settings: &gateway::Settings) -> Self {
        Self {
            text: p.text(),
            label: p.label(settings),
            person: p.person,
            recorded_at: p.frame,
            drawn_from: p.drawn_from,
        }
    }
}

/// One persona call. The reference reply, its timing and even whether it exists
/// stay with the evaluator.
///
/// ```compile_fail
/// fn read_answer(ask: &evals::persona::Ask<'_>) {
///     let _ = &ask.case.outcome;
/// }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Ask<'a> {
    pub card: &'a str,
    pub label: &'a Label,
    pub source: &'a SourceId,
    pub id: &'a str,
    pub text: &'a str,
    pub seed: u64,
}

/// What a persona is asked for.
pub trait Persona {
    /// One simulated reply's stance, 1 to 5, for each ask, in order. `None` where the
    /// call failed; an error when the persona could not be asked at all.
    fn stances(&self, asks: &[Ask]) -> Result<Vec<Option<u8>>, String>;
}

/// The typed reply of a persona call.
#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Stance {
    /// From 1, against, to 5, for.
    #[schemars(range(min = 1, max = 5))]
    pub stance: u8,
}

/// The persona through the gateway: the pinned prompt named here, with the card as text
/// derived from records and the message as a record, sent as one backtest batch.
pub struct ByGateway<'g> {
    pub gateway: &'g Gateway,
    pub prompt: String,
}

impl ByGateway<'_> {
    fn request(&self, ask: &Ask) -> Request {
        Request::new(&self.prompt, ask.seed)
            .with(Content::derived(ask.card, ask.label))
            .with(Content::record(ask.source.clone(), ask.id, ask.text))
    }
}

impl Persona for ByGateway<'_> {
    fn stances(&self, asks: &[Ask]) -> Result<Vec<Option<u8>>, String> {
        let requests: Vec<Request> = asks.iter().map(|a| self.request(a)).collect();
        self.gateway
            .batch::<Stance>(&requests)
            .into_iter()
            .map(|answer| match answer {
                Ok(Answer {
                    outcome: Outcome::Value(Stance { stance }),
                    ..
                }) if (1..=5).contains(&stance) => Ok(Some(stance)),
                Ok(_) => Ok(None),
                Err(refusal) => Err(refusal.to_string()),
            })
            .collect()
    }
}
