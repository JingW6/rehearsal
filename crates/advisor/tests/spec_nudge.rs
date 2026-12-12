//! `[Nudge]` on delivery: the three properties of `spec/tla/Nudge.tla`, searched by the
//! harness of package 0.3 over a real data folder and the real delivery code (Done when
//! 1: nothing is delivered after its date, nothing lapses unseen, and one open check-in
//! per trigger and subject). Each first-wording test fails with its switch on and passes
//! with it off.
//!
//! Every case starts from an empty data folder, in the time zone UTC, on Monday 9 March
//! 2026 at 07:00, the model's day 1. Opening a folder takes long, so each test thread
//! keeps one and empties delivery's tables between cases. The items are situations due by the
//! end of the model's due day; the check-in is meant for the working day before it. The
//! actions are the app's own:
//!
//! - surface and deliver_check_in: the next batch time today comes round, and delivery
//!   runs (08:30, 13:00, 17:30);
//! - next_day: while the server is up, the day's remaining batches run; then the clock
//!   turns to the next day, and a running server reads it;
//! - stop and start: the server stops, and at start delivery catches up once;
//! - fire: you write to Tomas and two days pass with no reply, then a sync fires the
//!   people pack's check-in trigger over the messages, every source read to now.

mod situation_support;
mod support;

use std::cell::RefCell;
use std::sync::OnceLock;

use advisor::delivery::{
    CheckInKind, CheckInState, Config as Delivering, Delivery, FirstWording, NudgeKind, NudgeState,
    Silent, clock,
};
use advisor::triggers::Template;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use kernel::engine::World;
use kernel::nouns::{EntityId, Event, EventId, EventType, Span, Time};
use situation_support::{templates, world};
use spec::nudge::{Config, Observation, Property, System, check};
use store::Db;
use support::scratch;

const CHECK_IN: &str = "before-the-date";
const TOMAS: &str = "tomas";

fn the_world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(world)
}

fn the_templates() -> &'static [Template] {
    static TEMPLATES: OnceLock<Vec<Template>> = OnceLock::new();
    TEMPLATES.get_or_init(templates)
}

thread_local! {
    /// This thread's data folder, emptied between cases.
    static FOLDER: RefCell<Option<Db>> = const { RefCell::new(None) };
}

/// This thread's data folder, with delivery's tables made and empty.
fn folder() -> Db {
    let db = FOLDER.with(|f| f.borrow_mut().take()).unwrap_or_else(|| {
        let db = Db::create(&scratch("nudge-spec")).unwrap();
        Delivery::new(&db, the_world(), config(1)).unwrap();
        db
    });
    db.write_sql(|tx| {
        tx.execute_batch(
            "DELETE FROM delivery_nudges; DELETE FROM delivery_batches;
             DELETE FROM delivery_checkins; DELETE FROM delivery_links;",
        )
    })
    .unwrap();
    db
}

fn config(limit: u32) -> Delivering {
    Delivering {
        daily_limit: limit,
        zone: TimeZone::UTC,
        review: None,
        ..Delivering::default()
    }
}

/// The model's day 1: Monday 9 March 2026.
fn day_one() -> Date {
    jiff::civil::date(2026, 3, 9)
}

fn day(n: u32) -> Date {
    day_one()
        .checked_add(jiff::Span::new().days(i64::from(n) - 1))
        .unwrap()
}

struct Real {
    db: Option<Db>,
    config: Config,
    flaws: Vec<FirstWording>,
    now: Time,
    up: bool,
    /// The messages you sent Tomas, none answered.
    sent: Vec<Event>,
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        let real = Real {
            db: Some(folder()),
            config: config.clone(),
            flaws: flaws.to_vec(),
            now: clock::at(&TimeZone::UTC, day(1), 7 * 60),
            up: true,
            sent: Vec::new(),
        };
        let zone = TimeZone::UTC;
        // Due by the end of the due day.
        let due = clock::start_of(&zone, day(config.due_day + 1));
        let d = real.delivery();
        for i in 0..config.items {
            d.queue(
                NudgeKind::Situation,
                &item(i),
                real.now,
                due,
                true,
                real.now,
            )
            .unwrap();
        }
        let date = clock::at(&zone, day(config.due_day), 12 * 60);
        let (ready, cutoff) = clock::before_date(&zone, &d.config().working_days, date);
        d.queue(NudgeKind::CheckIn, CHECK_IN, ready, cutoff, false, real.now)
            .unwrap();
        real
    }

    fn delivery(&self) -> Delivery<'_> {
        Delivery::new(
            self.db.as_ref().unwrap(),
            the_world(),
            config(self.config.limit),
        )
        .unwrap()
        .as_first_worded(&self.flaws)
    }

    fn deliver(&mut self) {
        self.delivery().deliver(&Silent, self.now).unwrap();
    }

    /// The next batch time today, if one is left.
    fn next_batch_today(&self) -> Option<Time> {
        let zone = TimeZone::UTC;
        clock::next_slot(&zone, &config(1).batch_times, self.now)
            .filter(|t| clock::date(&zone, *t) == clock::date(&zone, self.now))
    }

    fn batch(&mut self) {
        if let Some(next) = self.next_batch_today() {
            self.now = next;
            self.deliver();
        }
    }

    fn day_of(&self, t: Time) -> u32 {
        let d = clock::date(&TimeZone::UTC, t);
        (clock::days_between(day_one(), d) + 1) as u32
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        let db = self.db.take();
        FOLDER.with(|f| *f.borrow_mut() = db);
    }
}

fn item(i: usize) -> String {
    format!("item-{i}")
}

impl System for Real {
    fn surface(&mut self, _: usize) {
        self.batch();
    }

    fn deliver_check_in(&mut self) {
        self.batch();
    }

    fn next_day(&mut self) {
        let up = self.up;
        if up {
            while self.next_batch_today().is_some() {
                self.batch();
            }
        }
        let zone = TimeZone::UTC;
        self.now = clock::start_of_next(&zone, clock::date(&zone, self.now)).plus(Span(1));
        if up {
            self.deliver();
        }
    }

    fn stop(&mut self) {
        self.up = false;
    }

    fn start(&mut self) {
        self.up = true;
        self.deliver();
    }

    fn fire(&mut self) {
        let two_days_ago = Time(self.now.0 - 2 * 86_400 - 60);
        self.sent.push(Event {
            id: EventId::new(format!("to-tomas-{}", self.sent.len() + 1)),
            kind: EventType::new("people/message"),
            at: two_days_ago,
            recorded_at: two_days_ago,
            entities: vec![EntityId::new(TOMAS)],
            fields: Default::default(),
            content_key: None,
            supersedes: None,
            deleted: false,
            erased: false,
        });
        self.delivery()
            .fire_triggers_over(the_templates(), &self.sent, self.now, self.now)
            .unwrap();
    }

    fn observe(&self) -> Observation {
        let d = self.delivery();
        let mut surfaced = std::collections::BTreeSet::new();
        let mut missed = std::collections::BTreeSet::new();
        let mut check_in = None;
        for n in d.nudges().unwrap() {
            let i = (0..self.config.items).find(|i| item(*i) == n.of);
            match (n.kind, n.state, i) {
                (NudgeKind::Situation, NudgeState::Delivered, Some(i)) => {
                    surfaced.insert(i);
                }
                (NudgeKind::Situation, NudgeState::Missed, Some(i)) => {
                    missed.insert(i);
                }
                (NudgeKind::CheckIn, NudgeState::Delivered, _) if n.of == CHECK_IN => {
                    check_in = n.delivered_at.map(|t| self.day_of(t));
                }
                _ => {}
            }
        }
        let tomas = EntityId::new(TOMAS);
        let open_situations = d
            .check_ins()
            .unwrap()
            .iter()
            .filter(|c| {
                c.kind == CheckInKind::Trigger
                    && c.state == CheckInState::Open
                    && c.subject.as_ref() == Some(&tomas)
            })
            .count() as u32;
        Observation {
            surfaced,
            missed,
            check_in,
            open_situations,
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
    an_item_over_the_limit_expires_unseen,
    OverLimitExpires,
    NoSilentExpiry
);
first_wording!(
    a_check_in_is_delivered_after_its_date,
    LateCheckIn,
    CheckInBeforeDate
);
first_wording!(
    each_sync_opens_another_check_in,
    DuplicateSituation,
    OneSituation
);

#[test]
fn every_property_holds_on_delivery() {
    if let Err(found) = check(&Config::fixed(), Property::ALL, |c| Real::new(c, &[])) {
        panic!("the corrected rules must hold on delivery:\n{found}");
    }
}
