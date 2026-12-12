//! The nudge forecast (Build 16; design §02 "Surfacing is a forecast too", §08 "Nudge
//! forecast").
//!
//! Raising a situation says "this needs a decision by its deadline". That is a forecast,
//! "you will act on this inside its window", yes or no, at the trigger's past act rate,
//! committed to the ledger when the situation is raised.
//!
//! It is scored once, by the first of: you acted, you dismissed, it closed, the date
//! passed. Each is an event in the observed log that names the situation: a choice taken
//! (`advisor/took`: yes) or the situation ended without one (`advisor/ended`: no). The
//! question settles on the kernel's closed predicate "first of these", so the ledger's
//! own settle reads it, and the first event decides. Later events come later in the log
//! and never change it: every event about one situation is stamped inside its window, no
//! earlier than the one before, and its id sorts after the one before.

use std::collections::BTreeMap;

use kernel::engine::Frame;
use kernel::ledger::{Forecast, Origin, SetupKey};
use kernel::nouns::{EntityId, EventType, QuestionTemplateId, Time};
use kernel::questions::{AnswerShape, Controller, Distribution, GRACE, Predicate, Question};

use super::{ENDED, Situation, TOOK};

/// The question every nudge asks.
pub const TEMPLATE: &str = "advisor/nudge-v1";

/// "You will act on this inside its window", for a situation.
pub fn question(s: &Situation) -> Question {
    Question {
        template: QuestionTemplateId::new(TEMPLATE),
        subject: EntityId::new(&s.id),
        opened: s.raised_at,
        due: s.deadline,
        answer: AnswerShape::Outcomes(vec!["yes".into(), "no".into()]),
        settle: Some(Predicate::FirstOf {
            events: BTreeMap::from([
                ("yes".to_owned(), EventType::new(TOOK)),
                ("no".to_owned(), EventType::new(ENDED)),
            ]),
            otherwise: "no".into(),
        }),
        observer: None,
        void_if: Vec::new(),
        controlled_by: Controller::You,
        grace: GRACE,
        carriers: Vec::new(),
        stimulus: s.raised_by.clone(),
        conversation: Vec::new(),
    }
}

/// The nudge forecast: `p` on "yes".
pub fn forecast(question: Question, p: f64, now: Time) -> Forecast {
    let frame = Frame {
        as_of: question.opened,
        recorded_at: now,
        horizon: question.due,
        seed: 0,
        setup: SetupKey {
            template: question.template.clone(),
            observer: None,
            behaviours: Vec::new(),
            model: None,
            prompts: None,
        },
    };
    let distribution =
        Distribution::Outcomes([("yes".to_owned(), p), ("no".to_owned(), 1.0 - p)].into());
    Forecast::new(question, frame, distribution, Origin::Nudge, now)
}

/// A trigger's past act rate: of its situations that ended, the share you acted on, with
/// one of each added so a short record says little and an empty one says even odds.
pub fn act_rate(acted: usize, ended: usize) -> f64 {
    (acted as f64 + 1.0) / (ended as f64 + 2.0)
}

/// When an event about a situation is stamped: now, inside the nudge's window
/// `(raised, deadline]`, and no earlier than the event before it.
pub fn stamp(s: &Situation, now: Time, last: Option<Time>) -> Time {
    let floor = Time(s.raised_at.0 + 1);
    let at = Time(now.0.clamp(floor.0, s.deadline.0.max(floor.0)));
    match last {
        Some(l) if l > at => l,
        _ => at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_act_rate_is_even_with_no_record_and_moves_toward_the_record() {
        assert_eq!(act_rate(0, 0), 0.5);
        assert!((act_rate(7, 10) - 8.0 / 12.0).abs() < 1e-12);
        assert!(act_rate(0, 10) > 0.0, "never certain");
    }
}
