//! Scored forecasts under one set-up, written to the real ledger, and the badge the real
//! rule gives it.

use kernel::api::{LogId, Row, Store};
use kernel::engine::Frame;
use kernel::ledger::{
    Forecast, Loss, ObserverKey, Origin, Resolution, Resolved, Rule, Score, SettledBy, SetupKey,
};
use kernel::nouns::{EntityId, QuestionTemplateId, Time, Value};
use kernel::questions::Distribution;
use kernel::schema::Schema;
use scoring::ledger::Ledger;
use store::Db;

pub fn schema(db: &Db) -> Schema {
    super::installed(db)
        .into_iter()
        .fold(Schema::default(), |mut s, p| {
            s.merge(&p.schema);
            s
        })
}

/// The set-up key of `template`, settled by the code observer `key`.
pub fn setup(db: &Db, template: &str, key: ObserverKey) -> SetupKey {
    SetupKey::for_template(
        &schema(db),
        &QuestionTemplateId::new(template),
        &[key],
        None,
        None,
    )
    .unwrap()
}

/// `n` live forecasts of `template` under `setup`, each settled and scored well ahead of
/// all three baselines. `from` numbers them, so each call adds new ones.
pub fn score(db: &Db, template: &str, setup: &SetupKey, from: i64, n: i64) {
    let schema = schema(db);
    let t = &schema.questions[&QuestionTemplateId::new(template)];
    let mut rows = Vec::new();
    let at = Time(1_765_000_000 + from + n);
    for i in from..from + n {
        let opened = Time(1_765_000_000 + i);
        let question = t.fill(EntityId::new("tp/batch-1"), opened, vec![]);
        let frame = Frame {
            as_of: opened,
            recorded_at: at,
            horizon: question.due,
            seed: 1,
            setup: setup.clone(),
        };
        let dist = Distribution::Outcomes([("yes".into(), 0.9), ("no".into(), 0.1)].into());
        let f = Forecast::new(question, frame, dist, Origin::Shadow, at);
        let r = Resolution {
            id: format!("r-{}", f.id),
            forecast: f.id.clone(),
            found: Resolved::Value(Value::Text("yes".into())),
            by: SettledBy::Rule,
            cites: vec![],
            as_of: opened,
            recorded_at: at,
        };
        let s = Score {
            id: format!("s-{}", f.id),
            forecast: f.id.clone(),
            of: r.id.clone(),
            rule: Rule::Brier,
            value: Loss::Number(0.01),
            baselines: scoring::ledger::BASELINES
                .iter()
                .map(|k| (k.to_string(), Loss::Number(0.25)))
                .collect(),
            setup: setup.digest(),
            recorded_at: at,
        };
        rows.extend([Row::Forecast(f), Row::Resolution(r), Row::Score(s)]);
    }
    db.append(LogId::Ledger, at, &rows, None).unwrap();
}

/// Whether the real rule gives `setup` a badge on this ledger.
pub fn badged(db: &Db, setup: &SetupKey) -> bool {
    let ledger = Ledger::read(db, Time::LATEST).unwrap();
    scoring::select::badge(&ledger, &setup.digest()).is_some()
}
