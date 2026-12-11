//! The fourteen TLA+ specifications of `spec/tla/` as state-machine property tests
//! (design §08 "Lifecycles, checked" and §15 "One test per guarantee").
//!
//! Each module carries one specification:
//!
//! - its actions, as an [`Action`](server::Action) enum the search draws from;
//! - a [`System`](server::System) trait: what a real crate implements so the same action
//!   sequences drive its code;
//! - a reference [`Model`](server::Model) that implements the trait as the specification
//!   is written, with one switch per corrected flaw ([`Flaw`](server::Flaw)): a flaw
//!   switched on puts back the rule as first worded;
//! - its properties, and [`check`](server::check), which searches for a run of any
//!   implementation that breaks them and returns the shortest it finds.
//!
//! The harness plays the environment (the clock, the world, what arrives and when, which
//! launcher or worker moves next) and keeps the history a property needs. The system
//! under test makes its own decisions and reports what the harness reads.
//!
//! `tests/first_wording.rs` holds one test per written case of `spec/check.py`: with that
//! case's switch on the search breaks the property TLC broke, and with every switch off it
//! finds nothing. `tests/corrected.rs` holds one test per fixed case, with every property
//! that case checks.
//!
//! A crate that implements a trait carries the same properties in its own tests:
//!
//! ```text
//! spec::sync::check(&spec::sync::Config::fixed(), spec::sync::Property::ALL, |config| {
//!     Ingest::for_spec(config)
//! })
//! .unwrap();
//! ```

#![forbid(unsafe_code)]

pub mod harness;

pub mod action_item;
pub mod budget;
pub mod erase;
pub mod evidence;
pub mod hindsight;
pub mod job;
pub mod nudge;
pub mod revise;
pub mod server;
pub mod settle;
pub mod shadow;
pub mod situation;
pub mod sync;
pub mod trust;

pub use harness::Counterexample;
