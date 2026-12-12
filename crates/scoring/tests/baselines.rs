//! Sentence 3 of the issue and "done when" 4: three baselines per question template,
//! the global base rate, the entity's own past frequency and its last outcome carried
//! forward; scores are always reported beside them; "beats its baselines" means all
//! three, on the same forecasts.

mod support;

use std::collections::BTreeMap;

use kernel::api::Row;
use kernel::ledger::brier;
use kernel::nouns::Time;
use scoring::ledger::{
    BASELINES, GLOBAL_BASE_RATE, LAST_OUTCOME, Ledger, PAST_FREQUENCY, TrackRecord,
};
use support::*;

fn p(yes: f64) -> BTreeMap<String, f64> {
    BTreeMap::from([("yes".into(), yes), ("no".into(), 1.0 - yes)])
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-12
}

#[test]
fn a_score_carries_the_three_baselines_from_questions_closed_before_its_stimulus() {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new("three");
    let stub = Stub::saying(0.7);

    // Monday: Maya replies to the first, Dan to his, and Maya not to the second.
    deliver(
        &db,
        &s,
        &stub,
        &sent("q1", mon("10:00"), "chat", MAYA),
        mon("10:00"),
    );
    deliver(
        &db,
        &s,
        &stub,
        &sent("q3", mon("10:15"), "chat", DAN),
        mon("10:15"),
    );
    deliver(
        &db,
        &s,
        &stub,
        &received("r1", mon("10:30"), "chat", MAYA),
        mon("10:30"),
    );
    deliver(
        &db,
        &s,
        &stub,
        &received("r3", mon("11:00"), "chat", DAN),
        mon("11:00"),
    );
    deliver(
        &db,
        &s,
        &stub,
        &sent("q2", mon("11:00"), "chat", MAYA),
        mon("11:00"),
    );
    read_to(&db, "chat", mon("15:30"), mon("15:30"));
    s.settle(&db.db, mon("15:30")).unwrap();

    // Tuesday 09:00: answered by 09:30, but its window is still open at 10:00.
    deliver(
        &db,
        &s,
        &stub,
        &sent("q2b", tue("09:00"), "chat", MAYA),
        tue("09:00"),
    );
    deliver(
        &db,
        &s,
        &stub,
        &received("r2b", tue("09:30"), "chat", MAYA),
        tue("09:30"),
    );
    // The forecast whose baselines are checked.
    let (opened, _) = deliver(
        &db,
        &s,
        &stub,
        &sent("q4", tue("10:00"), "chat", MAYA),
        tue("10:00"),
    );
    deliver(
        &db,
        &s,
        &stub,
        &received("r4", tue("10:30"), "chat", MAYA),
        tue("10:30"),
    );

    let l = Ledger::read(&db.db, Time::LATEST).unwrap();
    let q4 = l
        .rows()
        .into_iter()
        .find(|r| r.id == opened[0].forecast.id)
        .unwrap();
    // Closed before 10:00: q1 yes, q3 yes (Dan), q2 no. Laplace: (2+1)/(3+2) and
    // (1+1)/(2+2); the last of Maya's is no.
    let want = BTreeMap::from([
        (GLOBAL_BASE_RATE.to_owned(), brier(&p(0.6), "yes")),
        (PAST_FREQUENCY.to_owned(), brier(&p(0.5), "yes")),
        (LAST_OUTCOME.to_owned(), brier(&p(0.0), "yes")),
    ]);
    assert_eq!(q4.baselines.len(), 3);
    for (name, value) in &want {
        assert!(
            close(q4.baselines[name].as_number().unwrap(), *value),
            "{name}: {} != {value}",
            q4.baselines[name]
        );
    }
    assert_eq!(q4.best_baseline.as_ref().unwrap().0, GLOBAL_BASE_RATE);

    // With nothing before it, every baseline is even.
    let q1 = l
        .rows()
        .into_iter()
        .find(|r| r.opened == mon("10:00"))
        .unwrap();
    for name in BASELINES {
        assert!(
            close(
                q1.baselines[name].as_number().unwrap(),
                brier(&p(0.5), "yes")
            ),
            "{name}"
        );
    }

    // Every score row in the ledger carries all three.
    for row in ledger_rows(&db) {
        if let Row::Score(s) = row {
            let names: Vec<&str> = s.baselines.keys().map(String::as_str).collect();
            assert_eq!(names, [GLOBAL_BASE_RATE, LAST_OUTCOME, PAST_FREQUENCY]);
        }
    }
}

/// Ten messages to Maya on ten working days; she replies where `replies` says. The
/// predictor gives `p` for each.
fn ten_days(name: &str, replies: &[bool], p: impl Fn(usize) -> f64) -> TrackRecord {
    let world = world();
    let s = scoring(&world);
    let db = Folder::new(name);
    let day = |i: usize| mon("09:00").plus(days(((i / 5) * 7 + i % 5) as i64));
    let index: BTreeMap<Time, usize> = (0..replies.len()).map(|i| (day(i), i)).collect();
    let predictor = By(|q: &kernel::questions::Question| p(index[&q.opened]));
    let mut setup = None;
    for (i, &reply) in replies.iter().enumerate() {
        let at = day(i);
        let (opened, _) = deliver(
            &db,
            &s,
            &predictor,
            &sent(&format!("m{i}"), at, "chat", MAYA),
            at,
        );
        setup = Some(opened[0].forecast.frame.setup.digest());
        if reply {
            let r = at.plus(hours(1));
            deliver(
                &db,
                &s,
                &predictor,
                &received(&format!("r{i}"), r, "chat", MAYA),
                r,
            );
        }
        let end = at.plus(hours(5));
        read_to(&db, "chat", end, end);
        s.settle(&db.db, end).unwrap();
    }
    let l = Ledger::read(&db.db, Time::LATEST).unwrap();
    l.track_record(&setup.unwrap()).unwrap()
}

#[test]
fn beating_the_baselines_means_all_three_on_the_same_forecasts() {
    let alternate: Vec<bool> = (0..10).map(|i| i % 2 == 0).collect();
    let knows = ten_days("knows", &alternate, |i| if i % 2 == 0 { 0.9 } else { 0.1 });
    assert_eq!((knows.scored, knows.compared), (10, 10));
    assert_eq!(knows.baselines.len(), 3);
    assert!(knows.beats_baselines, "{knows:?}");

    // She always replies, and it says 0.8: better than the global rate and her own
    // frequency, worse than carrying her last reply forward. Two of three is not enough.
    let always = vec![true; 10];
    let two = ten_days("two-of-three", &always, |_| 0.8);
    let score = two.score.as_ref().unwrap();
    assert_eq!(two.compared, 10);
    assert!(score < &two.baselines[GLOBAL_BASE_RATE], "{two:?}");
    assert!(score < &two.baselines[PAST_FREQUENCY], "{two:?}");
    assert!(score > &two.baselines[LAST_OUTCOME], "{two:?}");
    assert!(!two.beats_baselines);
}
