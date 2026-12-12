//! Issue #49: a pack behaviour reacts to the message you send and emits the reply, so the
//! engine's reply forecast is the behaviour's rate, not 0%. The issue's own reproduction:
//! an invented pack with one kind keyed by email and one reply question settled by
//! `scoring/reply`, two people, and one message from you to both, forecast by the
//! kernel's engine with the shipped forms.

mod support;

use std::collections::BTreeMap;
use std::path::Path;

use jiff::tz::TimeZone;
use kernel::engine::World;
use kernel::nouns::{Entity, EntityId, EventType, KindId, QuestionTemplateId, Value};
use kernel::schema::load_pack;
use scoring::calendar::{Calendars, Window, WorkingHours};
use scoring::{Engine, OpenRule, Scoring};
use support::*;

fn fx_person(id: &str) -> (EntityId, Entity) {
    let entity = Entity {
        id: EntityId::new(id),
        kind: KindId::new("fx/person"),
        keys: BTreeMap::from([("email".to_owned(), address(id))]),
        stated: BTreeMap::new(),
    };
    (entity.id.clone(), entity)
}

#[test]
fn a_pack_behaviour_that_answers_a_message_gives_the_reply_forecast_its_rate() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fx");
    let pack = load_pack(&dir, &[]).unwrap_or_else(|e| panic!("the fx pack does not load: {e}"));
    let world = World {
        schema: pack.full,
        entities: [YOU, MAYA, DAN].into_iter().map(fx_person).collect(),
        relations: Vec::new(),
    };
    let rules = vec![OpenRule {
        on: EventType::new("message"),
        when: BTreeMap::from([("is_from_self".to_owned(), Value::Bool(true))]),
        via: Vec::new(),
        opens: QuestionTemplateId::new("fx/replies-v1"),
        window: Window::Horizon,
    }];
    let mut s = Scoring::new(
        &world,
        rules,
        Calendars::only(WorkingHours::office(TimeZone::UTC)),
    );
    s.you = Some(EntityId::new(YOU));
    let forms = forms::all();
    let observers = s.observers();
    let engine = Engine {
        world: &world,
        forms: &forms,
        observers: &*observers,
        runs: 400,
        threads: 2,
    };
    let db = Folder::new("engine-reply");
    let at = mon("13:54");
    let (opened, _) = deliver(
        &db,
        &s,
        &engine,
        &sent_to("m1", at, "mail", &[MAYA, DAN]),
        at,
    );

    let mut said: Vec<(String, f64)> = opened
        .iter()
        .map(|o| {
            (
                o.forecast.question.subject.to_string(),
                p_yes(&o.forecast.distribution),
            )
        })
        .collect();
    said.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        said.iter().map(|(who, _)| who.as_str()).collect::<Vec<_>>(),
        [DAN, MAYA],
        "one forecast for each person the message went to"
    );
    // The behaviour answers six times in ten, an hour later, well inside the day.
    for (who, p) in &said {
        assert!((0.5..0.7).contains(p), "{who}: p(yes) = {p}");
    }
}
