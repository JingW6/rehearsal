//! `[Situation]` on the advisor: the four properties of `spec/tla/Situation.tla`, searched
//! by the harness of package 0.3 over a real data folder, the real advisor and the
//! scoring crate's settle (Done when 1: every situation ends, and its nudge forecast is
//! scored once). Each first-wording test fails with its switch on and passes with it off.
//!
//! Every case starts from a copy of one data folder in which Tomas's unanswered ask has
//! raised a situation, its choices played and shown. A step of the clock is a day; the
//! deadline is two days after it was raised. The actions are the app's own:
//!
//! - act: a message you sent to Tomas, which a scripted classifier assigns to the choice
//!   at 0.9, then the advisor's detection pass;
//! - dismiss: `dismiss`, as the command and the screen call it;
//! - self-close: Tomas's ask answered, then the advisor's self-close pass;
//! - review: the advisor's deadline pass;
//! - settle: the scoring crate's settle over the whole ledger, as the shared job runs it.
//!
//! A choice's forecasts are open while the decision is, settled once committed to the
//! ledger for the choice taken (from there only the ledger's settle touches them), and
//! void for the rest. The nudge counts as scored each time a row settles or corrects it.

mod situation_support;
mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

use advisor::situations::{self, Advisor, FirstWording, Role};
use advisor::triggers::Template;
use kernel::engine::World;
use kernel::nouns::{Span, Time};
use situation_support::*;
use spec::situation::{Choice, Config, Fc, Observation, Property, System, check};
use store::Db;
use support::scratch;

fn the_world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(world)
}

fn the_templates() -> &'static [Template] {
    static TEMPLATES: OnceLock<Vec<Template>> = OnceLock::new();
    TEMPLATES.get_or_init(templates)
}

struct Real {
    root: PathBuf,
    db: Db,
    flaws: Vec<FirstWording>,
    id: String,
    /// The listed choices, "do nothing" left out, in their order.
    listed: Vec<String>,
    nothing: String,
    step: i64,
    written: u32,
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        let root = scratch("situation-spec");
        fs::create_dir_all(&root).unwrap();
        fs::copy(
            template().join(store::folder::DB_FILE),
            root.join(store::folder::DB_FILE),
        )
        .unwrap();
        let db = Db::open(&root).unwrap();
        let mut real = Real {
            root,
            db,
            flaws: flaws.to_vec(),
            id: String::new(),
            listed: Vec::new(),
            nothing: String::new(),
            step: 0,
            written: 0,
        };
        let s = the_situation(&real.advisor());
        assert_eq!(
            s.deadline,
            raised().plus(Span(config.deadline as i64 * 86_400))
        );
        real.listed = s
            .choices
            .iter()
            .filter(|c| c.role != Role::DoNothing)
            .map(|c| c.choice.as_str().to_owned())
            .collect();
        assert_eq!(real.listed.len(), config.listed);
        real.nothing = choice_with(&s, Role::DoNothing).choice.as_str().to_owned();
        real.id = s.id;
        real
    }

    fn advisor(&self) -> Advisor<'_> {
        Advisor::new(&self.db, the_world(), the_templates().to_vec())
            .unwrap()
            .with_runs(runs())
            .with_classifier(Scripted)
            .as_first_worded(&self.flaws)
    }

    /// A minute into the day of this step.
    fn now(&self) -> Time {
        raised().plus(Span(self.step * 86_400 + 60))
    }

    fn next_id(&mut self, what: &str) -> String {
        self.written += 1;
        format!("{what}-{:03}", self.written)
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl System for Real {
    fn tick(&mut self) {
        self.step += 1;
    }

    fn act(&mut self, c: Choice) {
        let label = match c {
            Choice::Listed(i) => self.listed[i].clone(),
            Choice::Wait => self.nothing.clone(),
            Choice::Other => "other".to_owned(),
        };
        let id = self.next_id("sent");
        sent_to_tomas(&self.db, &id, self.now(), &format!("{label} 0.9"));
        self.advisor().detect(self.now()).unwrap();
    }

    fn dismiss(&mut self) {
        // Refused once it is no longer shown: the screen offers it only while it is.
        let _ = self.advisor().dismiss(&self.id, self.now());
    }

    fn self_close(&mut self) {
        let id = self.next_id("answered");
        answered(&self.db, &id, self.now());
        self.advisor().close_by_itself(self.now()).unwrap();
    }

    fn review(&mut self) {
        self.advisor().review(self.now()).unwrap();
    }

    fn settle(&mut self) {
        settle(&self.db, the_world(), self.now());
    }

    fn observe(&self) -> Observation {
        let s = self.advisor().situation(&self.id).unwrap();
        let fc = |choice: &str| match s.forecasts[choice] {
            situations::Fc::Open => Fc::Open,
            situations::Fc::Committed => Fc::Settled,
            situations::Fc::Void => Fc::Void,
        };
        let mut forecasts: std::collections::BTreeMap<Choice, Fc> = self
            .listed
            .iter()
            .enumerate()
            .map(|(i, c)| (Choice::Listed(i), fc(c)))
            .collect();
        forecasts.insert(Choice::Wait, fc(&self.nothing));
        Observation {
            forecasts,
            nudge_scores: settlement_rows(&self.db, s.nudge.as_ref().unwrap()) as u32,
        }
    }
}

macro_rules! first_wording {
    ($name:ident, $flaw:ident, $property:ident) => {
        #[test]
        fn $name() {
            let config = Config::written();
            let property = [Property::$property];
            let found = check(&config, &property, |c| Real::new(c, &[FirstWording::$flaw]))
                .expect_err(concat!(
                    "with ",
                    stringify!($flaw),
                    " on, the search must break ",
                    stringify!($property)
                ));
            assert_eq!(found.property, stringify!($property), "{found}");
            println!("{found}");

            if let Err(found) = check(&config, &property, |c| Real::new(c, &[])) {
                panic!(
                    "with the switch off, {} must hold:\n{found}",
                    stringify!($property)
                );
            }
        }
    };
}

first_wording!(
    nothing_at_the_deadline_leaves_forecasts_open,
    NothingAtDeadline,
    Ends
);
first_wording!(
    scoring_the_nudge_on_every_close_scores_it_twice,
    ScoredOnEveryClose,
    NudgeScoredOnce
);

#[test]
fn every_property_holds_on_the_advisor() {
    if let Err(found) = check(&Config::fixed(), Property::ALL, |c| Real::new(c, &[])) {
        panic!("the corrected rules must hold on the advisor:\n{found}");
    }
}
