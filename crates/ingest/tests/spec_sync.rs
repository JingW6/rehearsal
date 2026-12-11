//! `[Sync]` on the real store (done when 1): the properties of `spec/tla/Sync.tla`,
//! searched by the harness of package 0.3 over a real data folder. Each fails with its
//! first-wording switch on and passes with it off.
//!
//! Route `r` of the model is a source `route-r` that carries the same items, item `i`
//! being one message, "item i", from Maya. A route's step is what a sync does next for
//! it: read the page after its stored cursor (one item a page), or make the next durable
//! write of the item it holds. A crash drops what the route holds and has not written.

mod support;

use ingest::{FirstWording, Ingest, NoHooks, Pending};
use kernel::nouns::{SourceId, Time};
use spec::sync::{Config, Observation, Property, Route, System, check};
use store::Db;
use support::*;

fn route(r: Route) -> SourceId {
    SourceId::new(format!("route-{r}"))
}

fn item_time(i: u32) -> Time {
    t("2026-12-08T09:00:00Z").plus(hours(i64::from(i)))
}

fn body(i: u32) -> String {
    format!("item {i}")
}

struct Real {
    db: Db,
    flaws: Vec<FirstWording>,
    items: u32,
    readers: Vec<Stub>,
    holding: Vec<Option<Pending>>,
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        let db = folder("sync-spec");
        let readers = (0..config.routes)
            .map(|r| {
                let id = open_source(&db, route(r).as_str());
                let events = (1..=config.items)
                    .map(|i| {
                        message(
                            id.as_str(),
                            &format!("m{i}"),
                            item_time(i),
                            MAYA,
                            &[ME],
                            "thread",
                            &body(i),
                        )
                    })
                    .collect();
                Stub::new(&id, events, 1)
            })
            .collect();
        Real {
            db,
            flaws: flaws.to_vec(),
            items: config.items,
            readers,
            holding: (0..config.routes).map(|_| None).collect(),
        }
    }

    fn ingest(&self) -> Ingest<'_> {
        Ingest::as_first_worded(&self.db, &self.flaws).unwrap()
    }
}

/// Every step happens at one time: the store only asks that time never goes back.
fn now() -> Time {
    t("2026-12-10T12:00:00Z")
}

impl System for Real {
    fn step(&mut self, r: Route) {
        let held = self.holding[r].take();
        let ingest = self.ingest();
        match held {
            None => {
                let source = route(r);
                let from = ingest.cursor(&source).unwrap();
                let part = ingest
                    .read_page(&source, &self.readers[r], &from, now())
                    .unwrap();
                if part.staged.is_empty() {
                    return;
                }
                let batch = ingest.batch(vec![part]).unwrap();
                let pending = ingest.plan(&batch).unwrap();
                self.holding[r] = Some(pending);
            }
            Some(mut pending) => {
                let more = ingest.step(&mut pending, &NoHooks, now()).unwrap();
                if more {
                    self.holding[r] = Some(pending);
                }
            }
        }
    }

    fn crash(&mut self, r: Route) {
        self.holding[r] = None;
    }

    fn observe(&self) -> Observation {
        let cursor = (0..self.holding.len())
            .map(|r| {
                stored_cursor(&self.db, route(r).as_str())
                    .map(|(position, _)| position.parse().unwrap())
                    .unwrap_or(0)
            })
            .collect();
        let rows = observed(&self.db);
        let records = (1..=self.items)
            .map(|i| {
                rows.iter()
                    .filter(|e| text(e, "body_text") == body(i))
                    .count() as u32
            })
            .collect();
        Observation {
            cursor,
            idle: self.holding.iter().map(Option::is_none).collect(),
            records,
        }
    }
}

fn first_worded(config: Config, flaw: FirstWording, property: Property) {
    let found = check(&config, &[property], |c| Real::new(c, &[flaw]))
        .expect_err("the first wording breaks it");
    assert_eq!(found.property, format!("{property:?}"), "{found}");
}

#[test]
fn as_first_worded_the_cursor_saved_before_the_record_loses_it_in_a_crash() {
    first_worded(
        Config::written_cursor_first(),
        FirstWording::CursorFirst,
        Property::NoLoss,
    );
}

#[test]
fn as_first_worded_a_record_keyed_by_its_route_is_counted_once_per_route() {
    first_worded(
        Config::written_two_routes(),
        FirstWording::RouteKey,
        Property::CountedOnce,
    );
}

#[test]
fn corrected_a_crash_between_any_two_steps_loses_nothing_and_counts_nothing_twice() {
    if let Err(found) = check(&Config::fixed(), Property::ALL, |c| Real::new(c, &[])) {
        panic!("{found}");
    }
}
