//! `[Settle]` on the real store: the properties of `spec/tla/Settle.tla`, searched by the
//! harness of package 0.3 over a real data folder. Each fails with its first-wording
//! switch on and passes with it off.
//!
//! One forecast, that Maya replies to a message you sent at step 0; a step of the
//! model's clock is an hour. Source `s` of the model is a source the reply could come
//! through. A known source carried a message from Maya in the 90 days before, so it is a
//! carrier of the question; a late source was connected after the window closed. Reading
//! a source is one sync: the reply, if it holds it, and its cursor, then settling.

mod support;

use kernel::api::{LogId, Row, Store};
use kernel::nouns::{Time, Value};
use scoring::FirstWording;
use scoring::ledger::{Ledger, Status};
use spec::settle::{Config, Observation, Property, Resolution, Source, System, check};
use support::*;

fn time(n: u32) -> Time {
    t("2026-03-02T00:00:00Z").plus(hours(i64::from(n)))
}

fn source(s: Source) -> String {
    format!("s{s}")
}

struct Real {
    db: Folder,
    world: kernel::engine::World,
    flaws: Vec<FirstWording>,
    now: u32,
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        let real = Real {
            db: Folder::new("settle-spec"),
            world: people_world(hours(i64::from(config.due)), hours(i64::from(config.grace))),
            flaws: flaws.to_vec(),
            now: 0,
        };
        let s = scoring(&real.world).as_first_worded(&real.flaws);
        let before = time(0).plus(hours(-1));
        for k in (0..config.sources).filter(|k| !config.late.contains(k)) {
            let past = received(
                &format!("past-{k}"),
                time(0).plus(days(-10)),
                &source(k),
                MAYA,
            );
            deliver(&real.db, &s, &Stub::default(), &past, before);
        }
        let stimulus = sent("stimulus", time(0), "clock", MAYA);
        let (opened, _) = deliver(&real.db, &s, &Stub::saying(0.5), &stimulus, time(0));
        assert_eq!(opened.len(), 1);
        real
    }
}

impl System for Real {
    fn tick(&mut self) {
        self.now += 1;
    }

    fn read(&mut self, s: Source, t: u32, reply: Option<u32>) {
        let now = time(self.now);
        let rows: Vec<Row> = reply
            .map(|at| {
                let mut e = received("reply", time(at), &source(s), MAYA);
                e.recorded_at = now;
                Row::Event(e)
            })
            .into_iter()
            .collect();
        self.db
            .append(
                LogId::Observed,
                now,
                &rows,
                Some(&cursor(&source(s), time(t))),
            )
            .unwrap();
        self.settle();
    }

    fn settle(&mut self) {
        let s = scoring(&self.world).as_first_worded(&self.flaws);
        s.settle(&self.db.db, time(self.now)).unwrap();
    }

    fn observe(&self) -> Observation {
        let ledger = Ledger::read(&self.db.db, Time::LATEST).unwrap();
        let rows = ledger.rows();
        let resolution = match &rows[0].status {
            Status::Open => Resolution::Open,
            Status::Value(Value::Text(v)) if v == "yes" => Resolution::Yes,
            Status::Value(_) => Resolution::Silence,
            Status::Void(_) => Resolution::Void,
        };
        Observation { resolution }
    }
}

fn first_worded(config: Config, flaw: FirstWording, property: Property) {
    let found = check(&config, &[property], |c| Real::new(c, &[flaw]))
        .expect_err("the first wording breaks it");
    assert_eq!(found.property, format!("{property:?}"), "{found}");
}

#[test]
fn as_first_worded_silence_settles_before_the_reply_is_read() {
    first_worded(
        Config::written(),
        FirstWording::NoWatermark,
        Property::Truthful,
    );
}

#[test]
fn as_first_worded_a_late_reply_changes_nothing() {
    first_worded(
        Config::written_late_source(),
        FirstWording::NoCorrection,
        Property::TruthfulOnceRead,
    );
}

#[test]
fn corrected_silence_waits_for_every_known_source_and_the_forecast_closes() {
    if let Err(found) = check(
        &Config::fixed(),
        &[Property::Truthful, Property::Closes],
        |c| Real::new(c, &[]),
    ) {
        panic!("{found}");
    }
}

#[test]
fn corrected_with_a_late_source_a_late_reply_corrects_and_the_forecast_closes() {
    if let Err(found) = check(
        &Config::fixed_late_source(),
        &[Property::TruthfulOnceRead, Property::Closes],
        |c| Real::new(c, &[]),
    ) {
        panic!("{found}");
    }
}
