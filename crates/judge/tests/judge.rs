//! The judge (package 3.3, Builds 4 and 5; done when 4): a model with no tools reads a
//! reply against a fixed rubric. It never settles a question whose template names no
//! rubric. One judged settlement in twenty is put to you, and a rubric that agrees with
//! you less than 85% of the time stops settling until it is revised.

mod support;

use judge::checks::{self, AGREE, EVERY};
use judge::{Judge, JudgeError};
use kernel::api::{Cut, KernelError, LogId, Row, Store, commit};
use kernel::ledger::{Forecast, SettledBy};
use kernel::nouns::{EntityId, EventType, Time};
use kernel::questions::{AnswerShape, Log, Predicate, Question, Reading};
use proptest::prelude::*;
use store::Db;
use support::*;

fn no_baselines(_: &Forecast) -> Vec<(String, kernel::questions::Distribution)> {
    Vec::new()
}

/// Every resolution in the ledger by forecast: who settled it and what it found.
fn resolutions(db: &Db, at: Time) -> Vec<(String, SettledBy, String)> {
    db.read(LogId::Ledger, &Cut { recorded_at: at })
        .unwrap()
        .rows
        .into_iter()
        .filter_map(|r| match r {
            Row::Resolution(r) => Some((r.forecast.0, r.by, format!("{:?}", r.found))),
            _ => None,
        })
        .collect()
}

fn question(observer: Option<String>, predicate: bool, outcomes: Vec<String>) -> Question {
    let stance = template(&pack(), "people/stance-v1");
    Question {
        observer,
        settle: predicate.then(|| Predicate::EventBy {
            event: EventType::new("people/replied"),
        }),
        answer: AnswerShape::Outcomes(outcomes),
        ..stance.fill(EntityId::new("maya"), start(), Vec::new())
    }
}

fn five() -> Vec<String> {
    ["1", "2", "3", "4", "5"].map(String::from).to_vec()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// Done when 4: the judge reads a question only when its template names a rubric, has
    /// no predicate, and asks for the rubric's outcomes. Any other question gets no judge,
    /// and reading it never reaches the model.
    #[test]
    fn the_judge_never_settles_a_question_whose_template_names_no_rubric(
        observer in prop_oneof![
            Just(None),
            "[a-z]{1,6}/[a-z]{1,6}".prop_map(Some),
            Just(Some("people/stance".to_string())),
        ],
        predicate in any::<bool>(),
        outcomes in prop_oneof![Just(five()), Just(vec!["yes".to_string(), "no".to_string()])],
    ) {
        let db = folder("never");
        let model = Stored::default();
        let rubric = stance_rubric();
        let gateway = gateway(db.clone(), &model, std::slice::from_ref(&rubric));
        let mut book = Book::default();
        exchange(&db, &mut book, "maya", 0);
        model.store("reply-maya-0", "5");
        let judge = Judge::new(&gateway, &db, &book, vec![rubric]).unwrap();

        let q = question(observer.clone(), predicate, outcomes.clone());
        let names_rubric = !predicate
            && observer.as_deref() == Some("people/stance")
            && outcomes == five();
        prop_assert_eq!(judge.observer(&q).is_some(), names_rubric);

        let log = Log {
            events: db.read(LogId::Observed, &Cut { recorded_at: start().plus(days(1)) })
                .unwrap()
                .rows
                .into_iter()
                .filter_map(|r| match r { Row::Event(e) => Some(e), _ => None })
                .collect(),
            read_to: start().plus(days(1)),
            now: start().plus(days(1)),
        };
        if let Some(o) = judge.observers()(&q) {
            let reading = o.read(&log);
            if !names_rubric {
                prop_assert!(predicate, "only a predicate reads a question the judge may not");
                prop_assert_eq!(reading, Reading::Value {
                    value: kernel::nouns::Value::Text("yes".into()),
                    cites: vec![kernel::nouns::EventId::new("reply-maya-0")],
                });
            }
        }
        prop_assert_eq!(model.calls().len(), usize::from(names_rubric));
    }
}

/// End to end, done when 4: a forecast on a question that names no rubric and has no
/// predicate is refused, since nothing can settle it; the judge settles the stance
/// question, and the kernel's predicate the rest.
#[test]
fn only_a_question_naming_a_rubric_is_settled_by_the_judge() {
    let db = folder("e2e");
    let model = Stored::default();
    let rubric = stance_rubric();
    let gateway = gateway(db.clone(), &model, std::slice::from_ref(&rubric));
    let mut book = Book::default();
    let at = exchange(&db, &mut book, "maya", 0);
    model.store("reply-maya-0", "4");
    let judge = Judge::new(&gateway, &db, &book, vec![rubric]).unwrap();
    let observers = judge.observers();

    let pack = pack();
    let mut nameless = template(&pack, "people/stance-v1");
    nameless.observer = None;
    let mut unknown = template(&pack, "people/stance-v1");
    unknown.observer = Some("people/tone".into());
    for t in [&nameless, &unknown] {
        let refused = commit(&*db, &forecast(t, "maya", at), &*observers);
        assert!(
            matches!(refused, Err(KernelError::Refused(_))),
            "{refused:?}"
        );
    }

    let stance = forecast(&template(&pack, "people/stance-v1"), "maya", at);
    let within = forecast(&template(&pack, "people/replies_within-v1"), "maya", at);
    commit(&*db, &stance, &*observers).unwrap();
    commit(&*db, &within, &*observers).unwrap();
    let as_of = at.plus(hours(3));
    let (settled, _) = judge.settle(as_of, &no_baselines).unwrap();
    assert_eq!(settled.resolved, 2);

    let rows = resolutions(&db, as_of);
    let by = |f: &Forecast| rows.iter().find(|r| r.0 == f.id.0).cloned().unwrap();
    assert_eq!(by(&stance).1, SettledBy::Observer("people/stance".into()));
    assert!(by(&stance).2.contains("\"4\""), "{:?}", by(&stance));
    assert_eq!(by(&within).1, SettledBy::Rule);
    assert_eq!(
        model.calls().len(),
        1,
        "only the stance question reached the judge"
    );
}

/// The judge prompt carries no tools, is the rubric's version, and carries the reply and
/// the message it answers as untrusted records.
#[test]
fn the_judge_reads_the_reply_and_what_was_asked_against_the_rubric() {
    let db = folder("prompt");
    let model = Stored::default();
    let rubric = stance_rubric();
    let gateway = gateway(db.clone(), &model, std::slice::from_ref(&rubric));
    let mut book = Book::default();
    let at = exchange(&db, &mut book, "maya", 0);
    model.store("reply-maya-0", "5");
    let judge = Judge::new(&gateway, &db, &book, vec![rubric.clone()]).unwrap();
    commit_stances(&db, &*judge.observers(), "maya", 0..1);
    judge.settle(at.plus(hours(3)), &no_baselines).unwrap();

    let calls = model.calls();
    assert_eq!(calls.len(), 1);
    let prompt = &calls[0].prompt;
    assert_eq!(calls[0].seed, 0);
    assert!(
        prompt.contains("Rubric people/stance version 1"),
        "{prompt}"
    );
    for m in &rubric.outcomes {
        assert!(prompt.contains(&m.means), "{prompt}");
    }
    assert_eq!(first_record(prompt), Some("reply-maya-0"));
    assert!(prompt.contains("record=\"ask-maya-0\""), "{prompt}");
    assert!(prompt.contains("I will take item 0"), "{prompt}");
    assert!(prompt.contains("<untrusted_content>"), "{prompt}");
}

/// A judge whose rubric's prompt is not pinned at the rubric's version is refused.
#[test]
fn a_rubric_without_its_pinned_prompt_is_refused() {
    let db = folder("unpinned");
    let model = Stored::default();
    let rubric = stance_rubric();
    let gateway = gateway(db.clone(), &model, std::slice::from_ref(&rubric));
    let book = Book::default();
    let refused = Judge::new(&gateway, &db, &book, vec![revised(&rubric)]);
    assert!(matches!(refused, Err(JudgeError::Rubric(_))));
}

/// One judged settlement in twenty is put to you: the first, the twenty-first and the
/// forty-first of forty-five.
#[test]
fn one_judged_settlement_in_twenty_is_put_to_you() {
    let db = folder("twenty");
    let model = Stored::default();
    let rubric = stance_rubric();
    let gateway = gateway(db.clone(), &model, std::slice::from_ref(&rubric));
    let mut book = Book::default();
    for i in 0..45 {
        exchange(&db, &mut book, "maya", i);
        model.store(&format!("reply-maya-{i}"), "5");
    }
    let judge = Judge::new(&gateway, &db, &book, vec![rubric]).unwrap();
    commit_stances(&db, &*judge.observers(), "maya", 0..45);
    let (settled, put) = judge.settle(start().plus(days(46)), &no_baselines).unwrap();
    assert_eq!(settled.resolved, 45);
    assert_eq!(EVERY, 20);
    assert_eq!(put.iter().map(|c| c.n).collect::<Vec<_>>(), vec![1, 21, 41]);
    assert_eq!(checks::pending(&db).unwrap().len(), 3);

    // Settling again puts nothing new and asks the model nothing more.
    let calls = model.calls().len();
    let (_, again) = judge.settle(start().plus(days(47)), &no_baselines).unwrap();
    assert!(again.is_empty());
    assert_eq!(model.calls().len(), calls);
}

/// A rubric version that agrees with you less than 85% of the time stops settling, and
/// stays stopped; its revision settles what waited, and its count starts again.
#[test]
fn a_rubric_under_85_percent_stops_settling_until_it_is_revised() {
    let db = folder("stop");
    let model = Stored::default();
    let rubric = stance_rubric();
    // The texts grow as the days go; the judge reads them through a shared book.
    let view = Shared::default();
    let v1 = gateway(db.clone(), &model, std::slice::from_ref(&rubric));
    let judge = Judge::new(&v1, &db, &view, vec![rubric.clone()]).unwrap();

    // 141 settlements put eight checks: n = 1, 21, ..., 141.
    let mut book = Book::default();
    let (settled, put) = {
        for i in 0..141 {
            exchange(&db, &mut book, "maya", i);
            model.store(&format!("reply-maya-{i}"), "5");
        }
        view.0.borrow_mut().0.extend(std::mem::take(&mut book).0);
        commit_stances(&db, &*judge.observers(), "maya", 0..141);
        judge
            .settle(start().plus(days(141)), &no_baselines)
            .unwrap()
    };
    assert_eq!(settled.resolved, 141);
    assert_eq!(put.len(), 8);

    // Six agree, one does not: 6 of 7 is 86%, and it settles on.
    let now = start().plus(days(142));
    for c in &put[..6] {
        checks::answer(&db, &c.id, "5", now).unwrap();
    }
    checks::answer(&db, &put[6].id, "3", now).unwrap();
    let a = checks::agreement(&db, "people/stance", 1).unwrap();
    assert_eq!((a.answered, a.agreed, a.stopped), (7, 6, false));
    assert!(a.rate.unwrap() >= AGREE);

    // A check is answered once, and only with an outcome of the rubric.
    assert!(checks::answer(&db, &put[0].id, "4", now).is_err());
    assert!(checks::answer(&db, &put[7].id, "maybe", now).is_err());

    // One more disagreement: 6 of 8 is 75%, under 85%. It stops.
    checks::answer(&db, &put[7].id, "2", now).unwrap();
    let a = checks::agreement(&db, "people/stance", 1).unwrap();
    assert!(a.stopped, "{a:?}");

    // New replies wait: nothing is settled, and the model is not asked.
    let mut later = Book::default();
    for i in 150..153 {
        exchange(&db, &mut later, "maya", i);
        model.store(&format!("reply-maya-{i}"), "5");
    }
    view.0.borrow_mut().0.extend(later.0);
    let waiting = commit_stances(&db, &*judge.observers(), "maya", 150..153);
    let calls = model.calls().len();
    let (settled, _) = judge
        .settle(start().plus(days(154)), &no_baselines)
        .unwrap();
    assert_eq!(settled.resolved, 0);
    assert_eq!(settled.open, 3);
    assert_eq!(model.calls().len(), calls);

    // Revised: a new version, pinned. What waited settles, and its count starts again.
    let v2 = revised(&rubric);
    let gw2 = gateway(db.clone(), &model, std::slice::from_ref(&v2));
    let judge2 = Judge::new(&gw2, &db, &view, vec![v2]).unwrap();
    let (settled, put) = judge2
        .settle(start().plus(days(155)), &no_baselines)
        .unwrap();
    assert_eq!(settled.resolved, 3);
    // The first judgement of a reply stands: the revision reads only the three that
    // waited, not the 141 the first version read.
    assert_eq!(model.calls().len(), calls + 3);
    assert_eq!(
        put.iter().map(|c| (c.version, c.n)).collect::<Vec<_>>(),
        vec![(2, 1)]
    );
    let a = checks::agreement(&db, "people/stance", 2).unwrap();
    assert!(!a.stopped && a.answered == 0);
    let rows = resolutions(&db, start().plus(days(155)));
    for f in &waiting {
        assert!(
            rows.iter().any(|r| r.0 == f.id.0),
            "{} did not settle",
            f.id
        );
    }
    // The first version stays stopped.
    assert!(checks::agreement(&db, "people/stance", 1).unwrap().stopped);
}

/// A rubric version is never reworded: the same version with other wording is refused.
#[test]
fn a_rubric_version_is_never_reworded() {
    let db = folder("reworded");
    let model = Stored::default();
    let rubric = stance_rubric();
    let gw = gateway(db.clone(), &model, std::slice::from_ref(&rubric));
    let book = Book::default();
    Judge::new(&gw, &db, &book, vec![rubric.clone()]).unwrap();
    let mut reworded = revised(&rubric);
    reworded.version = rubric.version;
    let gw2 = gateway(db.clone(), &model, std::slice::from_ref(&reworded));
    assert!(matches!(
        Judge::new(&gw2, &db, &book, vec![reworded]),
        Err(JudgeError::Rubric(_))
    ));
}
