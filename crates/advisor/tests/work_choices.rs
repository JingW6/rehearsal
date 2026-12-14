//! #118. The choices a date at risk opens are compared on one outcome: does the project
//! land by its date? Played on the work pack's invented world, with Atlas started a week
//! before the frame, so its date is still ahead.

mod support;

use std::collections::BTreeMap;
use std::path::Path;

use advisor::runs::{Ask, Runner, Runs, Step};
use advisor::triggers;
use kernel::nouns::{ChoiceTemplateId, EntityId, Event, EventId, QuestionTemplateId, Time};
use kernel::schema::fixtures::load_fixtures;
use kernel::schema::load_pack;
use store::Db;
use support::{observe, scratch, t};

fn later() -> Time {
    t("2026-03-03T09:00:00Z")
}

#[test]
fn the_choices_of_a_date_at_risk_are_compared_on_whether_it_lands_by_its_date() {
    let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let people = load_pack(&packs.join("people"), &[]).expect("the people pack loads");
    let work = load_pack(&packs.join("work"), &[&people]).expect("the work pack loads");
    let fixtures = load_fixtures(&work).expect("its fixtures load");
    let (found, problems) = triggers::load(std::slice::from_ref(&work));
    assert_eq!(problems, Vec::<String>::new());
    let risk = found
        .iter()
        .find(|t| t.trigger == "work/date_at_risk-v1")
        .expect("a date-at-risk trigger");

    let as_of = t("2026-03-02T09:00:00Z");
    let mut started = Event::draft(
        "work/started",
        t("2026-02-23T09:00:00Z"),
        vec![EntityId::new("atlas")],
        BTreeMap::new(),
    );
    started.id = EventId::new("ev-atlas-started");
    started.recorded_at = t("2026-02-23T09:05:00Z");
    let mut events = fixtures.events.clone();
    events.push(started);
    let db = Db::create(&scratch("work-choices")).expect("a new data folder");
    observe(&db, &events);

    let runner = Runner::new(&db, &fixtures.world).unwrap();
    let ask = Ask {
        subject: EntityId::new("atlas"),
        choices: risk.opens.choices.clone(),
        situation: "Atlas's date".into(),
        lead: None,
        weights: BTreeMap::new(),
        as_of,
        horizon: None,
        wider: false,
        seed: 7,
        runs: Runs {
            first: 200,
            max: 200,
        },
    };
    runner
        .create("job", &ask, later())
        .expect("its choices share an outcome and play");
    assert_eq!(runner.work("job", later).unwrap(), Step::Settled);
    let shown = runner.shown("job", later()).unwrap();
    assert_eq!(
        shown.lead.question,
        QuestionTemplateId::new("work/lands_by-v1")
    );
    let share = |name: &str| {
        let id = ChoiceTemplateId::new(format!("work/{name}"));
        let c = shown
            .choices
            .iter()
            .find(|c| c.choice == id)
            .unwrap_or_else(|| panic!("no {id}"));
        assert_eq!((c.done, c.failed), (200, 0), "{id}");
        c.lead.raw
    };
    // Letting the date pass is a miss in every run.
    assert_eq!(share("hold_scope"), 0.0);
    // Otherwise its date arrives by the plan, and it misses at the fitted rate of 0.6.
    for name in ["wait", "ask_owner"] {
        let lands = share(name);
        assert!((lands - 0.4).abs() < 0.1, "{name}: {lands}");
    }
}

/// #118. Words about starting a project offer "start it now" beside what a date at risk
/// opens; other words do not.
#[test]
fn a_described_situation_about_starting_offers_the_start() {
    let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let people = load_pack(&packs.join("people"), &[]).expect("the people pack loads");
    let work = load_pack(&packs.join("work"), &[&people]).expect("the work pack loads");
    let fixtures = load_fixtures(&work).expect("its fixtures load");
    let (found, _) = triggers::load(std::slice::from_ref(&work));
    let db = Db::create(&scratch("work-start")).expect("a new data folder");
    observe(&db, &fixtures.events);
    let advisor = advisor::situations::Advisor::new(&db, &fixtures.world, found).unwrap();
    let atlas = EntityId::new("atlas");
    let offered = |words: &str, at: Time| -> Vec<String> {
        let s = advisor.describe(words, Some(&atlas), at).unwrap();
        s.choices.iter().map(|c| c.choice.to_string()).collect()
    };
    let start = "work/start".to_owned();
    for words in [
        "Start Atlas now or wait a week?",
        "Should we be starting the migration?",
    ] {
        let got = offered(words, later());
        assert!(got.contains(&start), "{words}: {got:?}");
        assert!(got.contains(&"work/wait".to_owned()), "{words}: {got:?}");
    }
    let got = offered("Atlas's date looks tight", t("2026-03-04T09:00:00Z"));
    assert!(!got.contains(&start), "{got:?}");
    // "restart" is not "start".
    let got = offered("Do we restart the review?", t("2026-03-05T09:00:00Z"));
    assert!(!got.contains(&start), "{got:?}");
}
