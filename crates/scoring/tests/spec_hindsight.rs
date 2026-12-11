//! `[Hindsight]` on the real store: the property of `spec/tla/Hindsight.tla`, searched by
//! the harness of package 0.3 over a real data folder. It fails with the first-wording
//! switch on and passes with it off.
//!
//! Record `r` is a message you sent Maya at step `r` of the model's clock; a step is an
//! hour. Each arrival is forecast before it is stored, then stored and settled, and then
//! a new version of a belief about Maya is written whose estimate lists every record it
//! was built from. What a forecast read is what the predictor was shown: the records in
//! its history, and the records behind the belief in its view.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use kernel::nouns::{Time, Value};
use scoring::FirstWording;
use spec::hindsight::{Config, Observation, Property, Record, System, check};
use support::*;

const SOURCE: &str = "clock";

fn time(n: u32) -> Time {
    t("2026-03-02T00:00:00Z").plus(hours(i64::from(n)))
}

fn record_of(id: &str) -> Record {
    id.strip_prefix('r')
        .and_then(|n| n.parse().ok())
        .expect("a record of the model")
}

struct Real {
    db: Folder,
    world: kernel::engine::World,
    flaws: Vec<FirstWording>,
    now: u32,
    stub: Stub,
    evidence: BTreeSet<Record>,
    version: u32,
}

impl System for Real {
    fn tick(&mut self) {
        self.now += 1;
    }

    fn arrive(&mut self, r: Record) {
        let s = scoring(&self.world).as_first_worded(&self.flaws);
        let now = time(self.now);
        let record = sent(&format!("r{r}"), time(r), SOURCE, MAYA);
        deliver(&self.db, &s, &self.stub, &record, now);
        self.evidence.insert(r);
        self.version += 1;
        let estimate: Vec<String> = self.evidence.iter().map(u32::to_string).collect();
        belief(&self.db, self.version, MAYA, &estimate.join(" "), now, now);
    }

    fn observe(&self) -> Observation {
        let mut inputs = BTreeMap::new();
        for shown in self.stub.shown.borrow().iter() {
            let r = (0..=self.now)
                .find(|n| time(*n) == shown.opened)
                .expect("opened at a record's time");
            let mut read: BTreeSet<Record> = shown
                .records
                .iter()
                .map(|id| record_of(id.as_str()))
                .collect();
            for belief in &shown.beliefs {
                let Value::Text(text) = belief else {
                    panic!("an estimate is text")
                };
                read.extend(
                    text.split_whitespace()
                        .map(|n| n.parse::<Record>().unwrap()),
                );
            }
            inputs.insert(r, read);
        }
        Observation { inputs }
    }
}

fn real(flaws: &[FirstWording]) -> Real {
    Real {
        db: Folder::new("hindsight-spec"),
        world: people_world(hours(1), days(7)),
        flaws: flaws.to_vec(),
        now: 0,
        stub: Stub::saying(0.5),
        evidence: BTreeSet::new(),
        version: 0,
    }
}

#[test]
fn as_first_worded_a_forecast_reads_what_happened_after_its_target() {
    let found = check(&Config::written(), &[Property::NoHindsight], |_| {
        real(&[FirstWording::LatestView])
    })
    .expect_err("the first wording breaks it");
    assert_eq!(found.property, "NoHindsight", "{found}");
}

#[test]
fn corrected_a_forecast_reads_only_what_came_before_its_target() {
    if let Err(found) = check(&Config::fixed(), Property::ALL, |_| real(&[])) {
        panic!("{found}");
    }
}
