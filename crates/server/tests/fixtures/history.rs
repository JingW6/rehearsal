//! Invented reply history for the real SQLite store. Commit in batches so ties
//! are common. Several forecasts cite the same reply, at different delays.
use std::collections::BTreeMap;

use kernel::api::{LogId, Row, Store};
use kernel::engine::Frame;
use kernel::ledger::{
    Correction, Forecast, Origin, Resolution, Resolved, Rule, Score, SettledBy, SetupKey,
};
use kernel::nouns::{EntityId, Event, EventId, Span, Time, Value};
use kernel::questions::{Distribution, QuestionTemplate};
use store::{Db, Target};

pub fn populate(db: &Db, now: Time, count: usize) {
    let world = server::wire::world(db).unwrap();
    let template = world.schema.questions.values().next().unwrap();
    let declared = server::wire::Loop::read(db)
        .unwrap()
        .scoring()
        .observer_keys;
    let setup =
        SetupKey::for_template(&world.schema, &template.question, &declared, None, None).unwrap();
    let digest = setup.digest();
    let forgotten = EntityId::new("forgotten");
    let mut events = Vec::new();
    let mut batch = Vec::new();
    for i in 1..=count {
        // One outside the score window. The rest commit in groups of 40.
        let at = if i == 1 {
            now.plus(Span(-31 * 86_400))
        } else {
            now.plus(Span(-((count - i) as i64 / 40 + 1) * 3600))
        };
        let erased = i == count;
        let cite = EventId::new(format!(
            "reply-{}",
            if erased || i == 1 {
                count + i
            } else {
                (count - i) / 10
            }
        ));
        let mut reply = Event::draft("message", at, vec![], BTreeMap::new());
        reply.id = cite.clone();
        reply.recorded_at = at;
        if erased {
            reply.entities.push(forgotten.clone());
        }
        events.push(Row::Event(reply));
        let f = forecast(template, &setup, i, at);
        // An interleaved backtest is never listed, counted, or used for display.
        if i == count - 2 {
            let mut hidden = f.clone();
            hidden.id = "backtest".into();
            hidden.origin = Origin::Backtest;
            batch.push(Row::Forecast(hidden));
        }
        let id = f.id.clone();
        batch.push(Row::Forecast(f));
        let corrected = i + 49 == count;
        let resolution = format!("result-{i}");
        let by = SettledBy::Observer("scoring/reply".into());
        let yes = Resolved::Value(Value::Text("yes".into()));
        let score = |of: &str, value: f64| {
            Row::Score(Score {
                id: format!("score-{of}"),
                forecast: id.clone(),
                of: of.into(),
                rule: Rule::Brier,
                value: kernel::ledger::Loss::Number(value),
                baselines: ["global_base_rate", "past_frequency", "last_outcome"]
                    .map(|key| (key.into(), kernel::ledger::Loss::Number(0.5)))
                    .into(),
                setup: digest.clone(),
                recorded_at: at,
            })
        };
        batch.push(Row::Resolution(Resolution {
            id: resolution.clone(),
            forecast: id.clone(),
            found: if corrected {
                Resolved::Value(Value::Text("no".into()))
            } else {
                yes.clone()
            },
            by: by.clone(),
            cites: if corrected {
                vec![]
            } else {
                vec![cite.clone()]
            },
            as_of: at,
            recorded_at: at,
        }));
        batch.push(score(&resolution, if corrected { 1.125 } else { 0.125 }));
        if corrected {
            batch.push(Row::Correction(Correction {
                id: "late".into(),
                forecast: id.clone(),
                replaces: resolution,
                found: yes,
                by,
                cites: vec![cite],
                as_of: at,
                recorded_at: at,
            }));
            batch.push(score("late", 0.125));
        }
        if i == 1 || (count - i).is_multiple_of(40) {
            db.append(LogId::Observed, at, &events, None).unwrap();
            db.append(LogId::Ledger, at, &batch, None).unwrap();
            events.clear();
            batch.clear();
        }
    }
    assert_eq!(db.erase(&Target::Entity(forgotten)).unwrap().records, 1);
}

pub(super) fn forecast(
    template: &QuestionTemplate,
    setup: &SetupKey,
    i: usize,
    at: Time,
) -> Forecast {
    let opened = at.plus(Span(-60 * (i as i64 % 10 + 1)));
    let question = template.fill(EntityId::new(format!("reader{i}")), opened, vec![]);
    let frame = Frame {
        as_of: opened,
        recorded_at: at,
        horizon: question.due,
        seed: i as u64,
        setup: setup.clone(),
    };
    Forecast::new(
        question,
        frame,
        Distribution::Outcomes(BTreeMap::from([("yes".into(), 0.75), ("no".into(), 0.25)])),
        Origin::Shadow,
        at,
    )
}

#[allow(dead_code)]
pub fn newest(db: &Db, now: Time) {
    let world = server::wire::world(db).unwrap();
    let template = world.schema.questions.values().next().unwrap();
    let declared = server::wire::Loop::read(db)
        .unwrap()
        .scoring()
        .observer_keys;
    let setup =
        SetupKey::for_template(&world.schema, &template.question, &declared, None, None).unwrap();
    let f = forecast(template, &setup, 99999, now);
    db.append(LogId::Ledger, now, &[Row::Forecast(f)], None)
        .unwrap();
}
