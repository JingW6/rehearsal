//! `[Shadow]` on the real store: the three properties of `spec/tla/Shadow.tla`, searched
//! by the harness of package 0.3 over a real data folder. Each fails with the
//! first-wording switch on and passes with it off.
//!
//! Stimulus `s` is a message you send to its own person through one source. A step of
//! the model's clock is an hour. A message sent at step `n` is dated half an hour before
//! it and is due half an hour after step `n + window`, so a reply read at any step up to
//! then is in the window, and the window has closed, with the source read past it, at the
//! step after.

mod support;

use kernel::nouns::{Span, Time, Value};
use scoring::ledger::{Ledger, Status};
use scoring::{FirstWording, Scoring};
use spec::shadow::{Config, Forecast, Observation, Property, Stimulus, System, check};
use support::*;

const PEOPLE: [&str; 3] = [MAYA, DAN, PRIYA];
const SOURCE: &str = "clock";

fn time(n: u32) -> Time {
    t("2026-03-02T00:00:00Z").plus(hours(i64::from(n)))
}

struct Real {
    db: Folder,
    world: kernel::engine::World,
    flaws: Vec<FirstWording>,
    now: u32,
    stub: Stub,
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        Real {
            db: Folder::new("shadow-spec"),
            world: people_world(hours(i64::from(config.window) + 1), days(7)),
            flaws: flaws.to_vec(),
            now: 1,
            stub: Stub::saying(0.5),
        }
    }

    fn scoring(&self) -> Scoring<'_> {
        scoring(&self.world).as_first_worded(&self.flaws)
    }
}

impl System for Real {
    fn tick(&mut self) {
        self.now += 1;
        read_to(&self.db, SOURCE, time(self.now), time(self.now));
    }

    fn send(&mut self, s: Stimulus) {
        let at = time(self.now).plus(Span(-1_800));
        let record = sent(&format!("s{s}"), at, SOURCE, PEOPLE[s]);
        deliver(
            &self.db,
            &self.scoring(),
            &self.stub,
            &record,
            time(self.now),
        );
    }

    fn reply(&mut self, s: Stimulus) {
        let at = time(self.now).plus(Span(-60));
        let record = received(&format!("r{s}"), at, SOURCE, PEOPLE[s]);
        deliver(
            &self.db,
            &self.scoring(),
            &self.stub,
            &record,
            time(self.now),
        );
    }

    fn settle(&mut self) {
        self.scoring().settle(&self.db.db, time(self.now)).unwrap();
    }

    fn observe(&self) -> Observation {
        let ledger = Ledger::read(&self.db.db, Time::LATEST).unwrap();
        let rows = ledger.rows();
        let forecasts = PEOPLE
            .iter()
            .map(
                |who| match rows.iter().find(|r| r.subject.as_str() == *who) {
                    None => Forecast::None,
                    Some(r) => match &r.status {
                        Status::Open => Forecast::Open,
                        Status::Value(Value::Text(v)) if v == "yes" => Forecast::Yes,
                        Status::Value(_) => Forecast::No,
                        Status::Void(why) => panic!("a reply window cannot void here: {why:?}"),
                    },
                },
            )
            .collect();
        Observation { forecasts }
    }
}

fn first_worded(property: Property) {
    let config = Config::written();
    let found = check(&config, &[property], |c| {
        Real::new(c, &[FirstWording::OpenOnReply])
    })
    .expect_err("the first wording breaks it");
    assert_eq!(found.property, format!("{property:?}"), "{found}");
}

#[test]
fn as_first_worded_silence_is_never_scored() {
    first_worded(Property::SilenceIsScored);
}

#[test]
fn as_first_worded_the_forecast_comes_after_its_answer() {
    first_worded(Property::ForecastFirst);
}

#[test]
fn corrected_every_sent_message_ends_scored_and_forecast_first() {
    let config = Config::fixed();
    if let Err(found) = check(&config, Property::ALL, |c| Real::new(c, &[])) {
        panic!("{found}");
    }
}
