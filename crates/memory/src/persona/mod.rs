//! Library code the people pack reads (package 3.3, Builds 3, 6 and 7; design §02 "What
//! is recorded about a person", §14 "Tie strength"). The pack itself holds data only.
//!
//! - [`Memory::persona`]: the persona builder. A card made from the person's own words,
//!   retrieved for the situation, and the active beliefs about them, as of a frame. It
//!   describes situations and behaviour, never character: each row is "when this, they
//!   did that", with a count and dates. Trait estimates are off, and there is no switch
//!   here that turns them on. Nothing dated at or after the frame, nothing recorded after
//!   it, and no candidate belief ever goes in.
//! - [`Memory::tie`]: tie strength for one pair of people, from how recently they
//!   exchanged words, how long they have, how many words, and the contacts they share.
//!   Never from a count of messages.

mod build;
mod tie;

pub use build::{Persona, PersonaRow, Situation};
pub use tie::{Tie, TieWeights};
