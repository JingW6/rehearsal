//! The kernel: twelve nouns, seven verbs and five traits (design §03).
//!
//! It names no person, message or money, holds no model client, baseline or rubric, and
//! depends on no other crate of this workspace. The library passes those in.
//!
//! - [`schema`]: kinds, relation types, event types and groundings; the pack and kind
//!   loader; the pack checks.
//! - [`engine`]: clock, queue, routing along relations, frames, seeded runs.
//! - [`questions`]: answer shapes, the closed set of settle predicates, observer results.
//! - [`ledger`]: forecasts, resolutions, correction rows, scores, the set-up key.
//! - [`nouns`]: time, events, entities, relations, beliefs and choices.
//! - [`api`]: the five traits and the seven verbs.

#![forbid(unsafe_code)]

pub mod api;
pub mod decimal;
pub mod engine;
pub mod ledger;
pub mod nouns;
pub mod questions;
pub mod schema;

/// The kernel's version. A pack states the range it supports.
pub const KERNEL_VERSION: &str = env!("CARGO_PKG_VERSION");
