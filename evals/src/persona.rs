//! The persona the fidelity test asks: a person's card and a message you sent them, and
//! the stance out of five their reply would take.
//!
//! A card is what package 3.1 builds from a person's records; here it is only its text,
//! the label its text carries, and the records it was drawn from, so the harness can
//! refuse a card built from records past the cut. [`ByGateway`] asks through the
//! gateway, so the persona prompt is pinned, carries no tools, and a backtest replays
//! from the cache.

use gateway::{Answer, Content, Gateway, Label, Outcome, Request};
use kernel::nouns::{EntityId, Time};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::fidelity::Case;

/// A person's card, as the fidelity test reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub person: EntityId,
    pub text: String,
    /// The rule and sources of the records the text was derived from, so that a card
    /// drawn from work data goes only where work data may.
    pub label: Label,
    /// The records it was drawn from, with their dates.
    pub drawn_from: Vec<(String, Time)>,
}

/// One persona call: this card, this message, this seed.
#[derive(Clone, Copy, Debug)]
pub struct Ask<'a> {
    pub card: &'a Card,
    pub case: &'a Case,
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
            .with(Content::derived(&ask.card.text, &ask.card.label))
            .with(Content::record(
                ask.case.source.clone(),
                &ask.case.id,
                &ask.case.text,
            ))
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
