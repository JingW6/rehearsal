//! Build 1: the date split. The oldest 60% of settled forecasts to tune, the next 20% to
//! accept, the newest 20% checked monthly at most.

mod support;

use std::collections::BTreeMap;

use evals::Refused;
use evals::split::{CHECK_EVERY, Dated, Split, settled};
use kernel::engine::Frame;
use kernel::ledger::{Correction, Forecast, Origin, Resolution, Resolved, SettledBy, SetupKey};
use kernel::nouns::{EntityId, ForecastId, QuestionTemplateId, Span, Time, Value};
use kernel::questions::{AnswerShape, Controller, Distribution, Question, VoidReason};
use scoring::ledger::Ledger;
use support::{days, t};

/// One settled item: its id, its date, and when its outcome was known.
#[derive(Clone, Debug, PartialEq)]
struct Item(&'static str, Time, Time);

impl Dated for Item {
    fn key(&self) -> &str {
        self.0
    }
    fn at(&self) -> Time {
        self.1
    }
    fn known_at(&self) -> Time {
        self.2
    }
}

fn day(n: i64) -> Time {
    t("2026-03-01T09:00:00Z").plus(days(n))
}

/// Ten items, one a day, each known an hour later, handed over out of order.
fn ten() -> Vec<Item> {
    const IDS: [&str; 10] = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
    let mut items: Vec<Item> = IDS
        .iter()
        .enumerate()
        .map(|(n, id)| Item(id, day(n as i64), day(n as i64).plus(Span(3_600))))
        .collect();
    items.reverse();
    items.swap(2, 7);
    items
}

fn ids<'a>(items: impl IntoIterator<Item = &'a Item>) -> Vec<&'static str> {
    items.into_iter().map(|i| i.0).collect()
}

#[test]
fn oldest_sixty_percent_tune_next_twenty_accept_newest_twenty_check() {
    let split = Split::new(ten()).unwrap();
    assert_eq!(ids(split.tune()), ["a", "b", "c", "d", "e", "f"]);
    assert_eq!(ids(split.accept()), ["g", "h"]);
    assert_eq!(ids(split.check(None, day(30)).unwrap()), ["i", "j"]);
    assert_eq!(split.accept_from(), day(6));
    assert_eq!(split.check_from(), day(8));
    // The fidelity test fits on the first 80%.
    assert_eq!(ids(split.fit()), ["a", "b", "c", "d", "e", "f", "g", "h"]);
}

#[test]
fn items_dated_the_same_as_a_cut_all_go_to_the_later_side() {
    let mut items = ten();
    // "f" moves to the day of "g", the first item to accept: both are accepted.
    items.iter_mut().find(|i| i.0 == "f").unwrap().1 = day(6);
    // "h" moves to the day of "i", the first item to check: both are checked.
    items.iter_mut().find(|i| i.0 == "h").unwrap().1 = day(8);
    let split = Split::new(items).unwrap();
    assert_eq!(ids(split.tune()), ["a", "b", "c", "d", "e"]);
    assert_eq!(ids(split.accept()), ["f", "g"]);
    assert_eq!(ids(split.check(None, day(30)).unwrap()), ["h", "i", "j"]);
    assert!(split.tune().iter().all(|i| i.at() < split.accept_from()));
    assert!(split.fit().iter().all(|i| i.at() < split.check_from()));
}

#[test]
fn a_training_side_holds_only_outcomes_known_before_its_cut() {
    let mut items = ten();
    // Sent on day 5, answered on day 7: after the cut to accept, before the cut to check.
    items.iter_mut().find(|i| i.0 == "f").unwrap().2 = day(7);
    // Sent on day 7, answered on day 9: after the cut to check.
    items.iter_mut().find(|i| i.0 == "h").unwrap().2 = day(9);
    let split = Split::new(items).unwrap();
    assert_eq!(ids(split.tune()), ["a", "b", "c", "d", "e"]);
    assert_eq!(ids(split.fit()), ["a", "b", "c", "d", "e", "f", "g"]);
    // Kept on its own side by date: it is still the accept side's.
    assert_eq!(ids(split.accept()), ["g", "h"]);
}

#[test]
fn the_newest_twenty_percent_is_checked_monthly_at_most() {
    let split = Split::new(ten()).unwrap();
    let now = day(100);
    assert!(split.check(None, now).is_ok());
    assert!(
        split
            .check(Some(now.plus(Span(-CHECK_EVERY.0))), now)
            .is_ok()
    );
    let last = now.plus(Span(-CHECK_EVERY.0 + 1));
    assert_eq!(
        split.check(Some(last), now),
        Err(Refused::CheckedRecently {
            last,
            next: last.plus(CHECK_EVERY),
        })
    );
    assert_eq!(CHECK_EVERY, days(30));
}

#[test]
fn records_must_be_both_dated_and_available_before_the_cut() {
    let split = Split::new(ten()).unwrap();
    let cut = split.check_from();
    let before = cut.plus(Span(-1));
    assert_eq!(
        split.admit([Item("r1", day(0), before), Item("r2", before, before)]),
        Ok(())
    );
    assert_eq!(
        split.admit([Item("r3", cut, before)]),
        Err(Refused::Leak {
            record: "r3".into(),
            at: cut,
            cut,
        })
    );
    for recorded_at in [cut, day(9)] {
        assert_eq!(
            split.admit([Item("r4", day(0), recorded_at)]),
            Err(Refused::Unavailable {
                item: "record r4".into(),
                recorded_at,
                cut,
            })
        );
    }
}

#[test]
fn too_few_to_split_is_refused() {
    let two: Vec<Item> = ten().into_iter().filter(|i| i.1 < day(2)).collect();
    assert_eq!(Split::new(two).unwrap_err(), Refused::TooFew { settled: 2 });
    // Three split one, one and one.
    let three: Vec<Item> = ten().into_iter().filter(|i| i.1 < day(3)).collect();
    let split = Split::new(three).unwrap();
    assert_eq!(ids(split.tune()), ["a"]);
    assert_eq!(ids(split.accept()), ["b"]);
    assert_eq!(ids(split.check(None, day(30)).unwrap()), ["c"]);
    // All on one day: there is no date to cut at.
    let same: Vec<Item> = ten()
        .into_iter()
        .map(|i| Item(i.0, day(0), day(1)))
        .collect();
    assert_eq!(
        Split::new(same).unwrap_err(),
        Refused::TooFew { settled: 10 }
    );
}

// ---------------------------------------------------------------------------
// Settled forecasts, read from the ledger

fn forecast(n: i64) -> Forecast {
    let template = QuestionTemplateId::new("people/replies");
    let opened = day(n);
    let question = Question {
        template: template.clone(),
        subject: EntityId::new("ann"),
        opened,
        due: opened.plus(days(2)),
        answer: AnswerShape::Outcomes(vec!["yes".into(), "no".into()]),
        settle: None,
        observer: None,
        void_if: vec![],
        controlled_by: Controller::Others,
        grace: days(7),
        carriers: vec![],
        stimulus: None,
        conversation: vec![],
    };
    let frame = Frame {
        as_of: opened,
        recorded_at: opened,
        horizon: opened.plus(days(2)),
        seed: 1,
        setup: SetupKey {
            template,
            observer: None,
            behaviours: vec![],
            model: None,
            prompts: None,
        },
    };
    let p = Distribution::Outcomes(BTreeMap::from([("yes".into(), 0.6), ("no".into(), 0.4)]));
    Forecast::new(question, frame, p, Origin::Backtest, opened)
}

fn resolved(f: &ForecastId, id: &str, found: Resolved, at: Time) -> kernel::api::Row {
    kernel::api::Row::Resolution(Resolution {
        id: id.into(),
        forecast: f.clone(),
        found,
        by: SettledBy::Rule,
        cites: vec![],
        as_of: at,
        recorded_at: at,
    })
}

fn corrected(
    f: &ForecastId,
    id: &str,
    replaces: &str,
    found: Resolved,
    at: Time,
) -> kernel::api::Row {
    kernel::api::Row::Correction(Correction {
        id: id.into(),
        forecast: f.clone(),
        replaces: replaces.into(),
        found,
        by: SettledBy::Rule,
        cites: vec![],
        as_of: at,
        recorded_at: at,
    })
}

#[test]
fn the_split_is_over_settled_forecasts_by_the_date_they_opened() {
    // Twelve forecasts a day apart, committed out of date order. Day 10 stays open, day
    // 3 is void, day 7 was void until a correction found a value, and day 4 had a value
    // until a correction made it void. Nine stand settled with a value.
    let order = [5, 0, 11, 2, 9, 1, 3, 10, 4, 6, 7, 8];
    let mut rows = Vec::new();
    for n in order {
        let f = forecast(n);
        let id = f.id.clone();
        rows.push(kernel::api::Row::Forecast(f));
        let at = day(n).plus(Span(12 * 3_600));
        let yes = Resolved::Value(Value::Text("yes".into()));
        match n {
            10 => {}
            3 => rows.push(resolved(
                &id,
                "r3",
                Resolved::Void(VoidReason::NotObservable),
                at,
            )),
            7 => {
                rows.push(resolved(
                    &id,
                    "r7",
                    Resolved::Void(VoidReason::NotObservable),
                    at,
                ));
                rows.push(corrected(&id, "c7", "r7", yes, at.plus(days(3))));
            }
            4 => {
                rows.push(resolved(&id, "r4", yes, at));
                rows.push(corrected(
                    &id,
                    "c4",
                    "r4",
                    Resolved::Void(VoidReason::Erased),
                    at,
                ));
            }
            _ => rows.push(resolved(&id, &format!("r{n}"), yes, at)),
        }
    }
    let all = settled(&Ledger::from_rows(rows));
    let opened: Vec<Time> = {
        let mut o: Vec<Time> = all.iter().map(|s| s.at()).collect();
        o.sort();
        o
    };
    assert_eq!(
        opened,
        [0, 1, 2, 5, 6, 7, 8, 9, 11].map(day).to_vec(),
        "open, void and voided forecasts are left out"
    );
    let seven = all.iter().find(|s| s.at() == day(7)).unwrap();
    assert_eq!(
        seven.known_at(),
        day(10).plus(Span(12 * 3_600)),
        "known when its current row was recorded"
    );
    assert_eq!(seven.found, Value::Text("yes".into()));

    let split = Split::new(all).unwrap();
    let dates = |xs: Vec<&evals::split::Settled>| xs.iter().map(|s| s.at()).collect::<Vec<_>>();
    assert_eq!(dates(split.tune()), [0, 1, 2, 5, 6].map(day).to_vec());
    assert_eq!(
        dates(split.accept().iter().collect()),
        [7, 8].map(day).to_vec()
    );
    assert_eq!(
        dates(split.check(None, day(60)).unwrap().iter().collect()),
        [9, 11].map(day).to_vec()
    );
}
