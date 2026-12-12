#[path = "../../learn/tests/support/mod.rs"]
mod history;
use history::*;
use kernel::nouns::EventId;
use memory::{Memory, Outcome};

#[test]
fn only_the_settlement_that_moved_the_belief_names_it() {
    let db = folder("decision-feedback");
    let now = t("2026-10-03T00:00:00Z");
    let m = Memory::open(&db).unwrap();
    let b = m
        .state(&claim(MAYA, "the plan changes", "asks for a date"), now)
        .unwrap();
    let at = now.plus(days(1));
    let f = forecast(REPLY, MAYA, now, at, yes_no(0.6), vec![]);
    let other = forecast(REPLY, MAYA, now, at, yes_no(0.4), vec![]);
    for row in [&f, &other] {
        append(&db, at, settled(row, yes(), at, &[]));
    }
    let outcome = Outcome {
        forecast: f.id.clone(),
        row: resolution(&f, yes(), at).id,
        record: EventId::new("record-1"),
        thread: "t".into(),
        at,
        observed: 1.,
        stated: 0.6,
        situation: vec![],
    };
    m.step(&b, &outcome, at).unwrap();
    let v = server::views::ledger::view(&db, at, &[]).unwrap();
    let rows = &v.panels.forecasts.data().rows;
    assert_eq!(rows[0].changed.as_deref(), Some("none"));
    assert!(
        rows[1]
            .changed
            .as_ref()
            .unwrap()
            .contains("asks for a date"),
        "{rows:?}"
    );
}

mod support;

#[test]
fn approving_the_weekly_review_changes_the_set_and_closes_the_old_activation() {
    use advisor::delivery::{Config, Delivery, Silent};
    use kernel::nouns::Span;
    use learn::fidelity::{Fidelity, Setup};
    let root = support::folder("approval");
    let db = store::Db::open(&root).unwrap();
    let w = server::wire::world(&db).unwrap();
    let monday = t("2026-03-16T09:00:00Z");
    let now = monday.plus(Span(60));
    let learn = learn::Learn::open(&db).unwrap();
    let fidelity = Fidelity::open(&db).unwrap();
    let old = fidelity
        .observe(
            &Setup {
                model: "stored".into(),
                prompts: "A".into(),
            },
            monday,
        )
        .unwrap();
    db.write_sql(|tx|tx.execute(
        r#"INSERT INTO learn_proposals (id,week,change,reason,state,current,candidate,accepted_on,at)
        VALUES ('p',?1,'{"to":"card_fields","fields":["behaviour","count"]}','keep the count','proposed',0.2,0.1,12,?2)"#,
        [scoring::calibrate::week_of(monday).0,monday.0-3600])).unwrap();
    let d = Delivery::new(
        &db,
        &w,
        Config {
            zone: jiff::tz::TimeZone::UTC,
            ..Default::default()
        },
    )
    .unwrap();
    d.tick(&[], &Silent, monday.plus(Span(-60))).unwrap();
    d.tick(&[], &Silent, now).unwrap();
    let check = d
        .board(now)
        .unwrap()
        .check_ins
        .into_iter()
        .find(|c| c.review.is_some())
        .unwrap();
    let clock = support::clock();
    clock.set(now);
    let server = support::start(support::options(&root, &clock).routes(vec![
        server::core_routes(),
        server::decision::routes::<advisor::rehearse::Unwired>(),
    ]));
    let (code, body) = support::send_json(
        server.info(),
        "POST",
        &format!("/decision/review/{}", check.id),
        &serde_json::json!({"answer":"approve"}),
    );
    assert_eq!(code, 200, "{body}");
    assert_eq!(
        learn.weekly_proposal(monday).unwrap().unwrap().state,
        learn::proposal::State::Applied
    );
    assert_ne!(old.n, fidelity.current().unwrap().unwrap().n);
}
