//! Which choice you took, read from what you sent (Build 11; design §08 "Which choice
//! you took").
//!
//! A message you sent in the situation's thread, to its subject, after it was raised and
//! by its deadline, is given to a classifier with the situation's choices. If it assigns
//! the message to exactly one choice, or to something not listed, at 0.8 or more, that is
//! the choice taken. Below that the app asks you once which choice it was. Each message
//! is read once.
//!
//! The message is data. The classifier reads it to sort it among the choices and follows
//! nothing in it.

use kernel::engine::World;
use kernel::nouns::Event;
use scoring::observe::{Handles, MESSAGE, is_about, is_from_self, thread_of};

use super::choices::Drafted;
use super::{SURE, Situation};

/// How likely a message carries out each choice, in their order, and something not
/// listed.
#[derive(Clone, Debug, PartialEq)]
pub struct Classified {
    pub choices: Vec<f64>,
    pub other: f64,
}

/// What a message was assigned to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    Choice(usize),
    Other,
}

/// Sorts a message you sent among a situation's choices.
pub trait Classify {
    fn classify(&self, message: &Event, choices: &[Drafted]) -> Result<Classified, String>;
}

/// No model is set up: no message is assigned, so the app asks.
pub struct NoModel;

impl Classify for NoModel {
    fn classify(&self, _: &Event, _: &[Drafted]) -> Result<Classified, String> {
        Err("no model is set up to read which choice a message carries out".into())
    }
}

/// The one label at 0.8 or more, if exactly one is.
pub fn assign(c: &Classified) -> Option<Label> {
    let mut sure = c
        .choices
        .iter()
        .enumerate()
        .filter(|(_, p)| **p >= SURE)
        .map(|(i, _)| Label::Choice(i))
        .chain((c.other >= SURE).then_some(Label::Other));
    let first = sure.next()?;
    sure.next().is_none().then_some(first)
}

/// The messages that could show the choice taken, oldest first: sent by you, to the
/// subject, in the situation's thread when it has one, after it was raised and by its
/// deadline, and not read before.
pub fn candidates<'e>(s: &Situation, world: &World, events: &'e [Event]) -> Vec<&'e Event> {
    let handles = Handles::of_world(world);
    let mut out: Vec<&Event> = events
        .iter()
        .filter(|e| e.kind.as_str() == MESSAGE && is_from_self(e))
        .filter(|e| s.raised_at < e.at && e.at <= s.deadline)
        .filter(|e| is_about(e, &s.subject, &handles))
        .filter(|e| match &s.thread {
            Some(t) => thread_of(e) == Some(t.as_str()),
            None => true,
        })
        .filter(|e| !s.considered.contains(&e.id))
        .collect();
    out.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_one_label_at_point_eight_or_more_is_assigned() {
        let c = |choices: &[f64], other| Classified {
            choices: choices.to_vec(),
            other,
        };
        assert_eq!(assign(&c(&[0.1, 0.85, 0.05], 0.0)), Some(Label::Choice(1)));
        assert_eq!(assign(&c(&[0.1, 0.8, 0.05], 0.0)), Some(Label::Choice(1)));
        assert_eq!(assign(&c(&[0.1, 0.79, 0.05], 0.0)), None);
        assert_eq!(assign(&c(&[0.9, 0.85, 0.0], 0.0)), None, "two at 0.8: ask");
        assert_eq!(assign(&c(&[0.1, 0.0, 0.0], 0.9)), Some(Label::Other));
        assert_eq!(assign(&c(&[0.9, 0.0, 0.0], 0.9)), None);
    }
}
