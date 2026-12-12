//! Issue #58, the Ledger's header. In a ledger holding a yes-or-no reply, a question with
//! three outcomes and two numbers in unlike units, the pooled score is the mean Brier
//! score of the forecasts with named outcomes only. Its sample size and its baselines come
//! from those same forecasts. A pinball loss is in its question's own unit, so it pools
//! with nothing. A correction replaces the earlier score once, and a score stored under
//! the first Brier convention is read in the current one.

mod support;

use std::collections::{BTreeMap, BTreeSet};

use kernel::api::Row;
use kernel::engine::Frame;
use kernel::ledger::{
    Correction, Forecast, Loss, Origin, Resolution, Resolved, Rule, Score, SettledBy, SetupKey,
    score,
};
use kernel::nouns::{EntityId, ForecastId, QuestionTemplateId, Span, Time, Value};
use kernel::questions::{AnswerShape, Controller, Distribution, Quantile, Question};
use scoring::ledger::{GLOBAL_BASE_RATE, LAST_OUTCOME, Ledger, PAST_FREQUENCY};
use support::t;

const NAMES: [&str; 3] = [GLOBAL_BASE_RATE, PAST_FREQUENCY, LAST_OUTCOME];

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-12
}

fn outcomes(names: &[&str]) -> AnswerShape {
    AnswerShape::Outcomes(names.iter().map(|n| n.to_string()).collect())
}

fn said(p: &[(&str, f64)]) -> Distribution {
    Distribution::Outcomes(p.iter().map(|(n, v)| (n.to_string(), *v)).collect())
}

fn yes(p: f64) -> Distribution {
    said(&[("yes", p), ("no", 1.0 - p)])
}

fn range(unit: &str, [lo, mid, hi]: [f64; 3]) -> Distribution {
    Distribution::Quantiles {
        unit: unit.into(),
        points: [(0.1, lo), (0.5, mid), (0.9, hi)]
            .into_iter()
            .map(|(level, value)| Quantile { level, value })
            .collect(),
    }
}

fn text(v: &str) -> Value {
    Value::Text(v.into())
}

/// Ledger rows in the order they are recorded.
#[derive(Default)]
struct Rows(Vec<Row>);

impl Rows {
    fn forecast(
        &mut self,
        template: &str,
        subject: &str,
        answer: AnswerShape,
        d: Distribution,
        opened: Time,
    ) -> Forecast {
        let q = Question {
            template: QuestionTemplateId::new(template),
            subject: EntityId::new(subject),
            opened,
            due: opened.plus(Span(86_400)),
            answer,
            settle: None,
            observer: None,
            void_if: Vec::new(),
            controlled_by: Controller::Others,
            grace: Span(7 * 86_400),
            carriers: Vec::new(),
            stimulus: None,
            conversation: Vec::new(),
        };
        let frame = Frame {
            as_of: opened,
            recorded_at: opened,
            horizon: q.due,
            seed: 1,
            setup: SetupKey {
                template: q.template.clone(),
                observer: None,
                behaviours: Vec::new(),
                model: Some("fixed".into()),
                prompts: None,
            },
        };
        let f = Forecast::new(q, frame, d, Origin::Shadow, opened);
        self.0.push(Row::Forecast(f.clone()));
        f
    }

    /// A resolution, or a correction of `replaces`, scored by the kernel beside three
    /// baselines. Returns the row's id.
    fn settle(
        &mut self,
        f: &Forecast,
        found: Value,
        at: Time,
        replaces: Option<&str>,
        baselines: [Distribution; 3],
    ) -> String {
        let id = self.found(f, found.clone(), at, replaces);
        let (rule, value) = score(&f.distribution, &found).expect("the value fits the shape");
        let baselines = NAMES
            .iter()
            .zip(baselines)
            .map(|(n, d)| (n.to_string(), score(&d, &found).unwrap().1))
            .collect();
        self.score(f, &id, at, rule, value, baselines);
        id
    }

    fn found(&mut self, f: &Forecast, found: Value, at: Time, replaces: Option<&str>) -> String {
        let id = format!(
            "row-{}-{}-{}",
            f.question.template, f.question.subject, at.0
        );
        self.0.push(match replaces {
            None => Row::Resolution(Resolution {
                id: id.clone(),
                forecast: f.id.clone(),
                found: Resolved::Value(found),
                by: SettledBy::Rule,
                cites: Vec::new(),
                as_of: at,
                recorded_at: at,
            }),
            Some(before) => Row::Correction(Correction {
                id: id.clone(),
                forecast: f.id.clone(),
                replaces: before.into(),
                found: Resolved::Value(found),
                by: SettledBy::Rule,
                cites: Vec::new(),
                as_of: at,
                recorded_at: at,
            }),
        });
        id
    }

    fn score(
        &mut self,
        f: &Forecast,
        of: &str,
        at: Time,
        rule: Rule,
        value: Loss,
        baselines: BTreeMap<String, Loss>,
    ) {
        self.0.push(Row::Score(Score {
            id: format!("score-{of}"),
            forecast: f.id.clone(),
            of: of.into(),
            rule,
            value,
            baselines,
            setup: f.frame.setup.digest(),
            recorded_at: at,
        }));
    }
}

/// Maya's reply, corrected; Dan's reply, scored under the first convention; Dan's stance
/// out of three; a delay in days; an offer in dollars. All live, all scored by `now`.
fn mixed() -> (Rows, Time) {
    let mut rows = Rows::default();
    let sent = t("2026-12-07T10:30:00Z");
    let asked = t("2026-12-08T09:00:00Z");
    let reply = rows.forecast(
        "fx/replies-v1",
        "maya",
        outcomes(&["yes", "no"]),
        yes(0.62),
        sent,
    );
    let legacy = rows.forecast(
        "fx/replies-v1",
        "dan",
        outcomes(&["yes", "no"]),
        yes(0.27),
        sent,
    );
    let stance = rows.forecast(
        "fx/stance-v1",
        "dan",
        outcomes(&["agree", "ask", "refuse"]),
        said(&[("agree", 0.5), ("ask", 0.3), ("refuse", 0.2)]),
        asked,
    );
    let delay = rows.forecast(
        "fx/delay-v1",
        "maya",
        AnswerShape::Number {
            unit: "days".into(),
        },
        range("days", [1.0, 3.0, 6.0]),
        asked,
    );
    let offer = rows.forecast(
        "fx/offer-v1",
        "dan",
        AnswerShape::Number { unit: "USD".into() },
        range("USD", [900.0, 1000.0, 1200.0]),
        asked,
    );

    // First read: no reply from Maya; Dan's silence, scored as the first convention
    // stored it, (0.27 − 0)² + (0.73 − 1)², with even baselines at 0.5.
    let first = t("2026-12-08T10:30:00Z");
    let even = || yes(0.5);
    let wrong = rows.settle(&reply, text("no"), first, None, [even(), even(), even()]);
    let of = rows.found(&legacy, text("no"), first, None);
    rows.score(
        &legacy,
        &of,
        first,
        Rule::BrierSummed,
        Loss::Number(0.1458),
        NAMES
            .iter()
            .map(|n| (n.to_string(), Loss::Number(0.5)))
            .collect(),
    );

    // Late evidence: Maya did reply. The correction's score replaces the first.
    rows.settle(
        &reply,
        text("yes"),
        t("2026-12-09T09:00:00Z"),
        Some(&wrong),
        [yes(0.5), yes(0.6), yes(0.0)],
    );

    let later = t("2026-12-09T10:00:00Z");
    let third = 1.0 / 3.0;
    rows.settle(
        &stance,
        text("ask"),
        later,
        None,
        [
            said(&[("agree", third), ("ask", third), ("refuse", third)]),
            said(&[("agree", 0.25), ("ask", 0.5), ("refuse", 0.25)]),
            said(&[("agree", 1.0), ("ask", 0.0), ("refuse", 0.0)]),
        ],
    );
    rows.settle(
        &delay,
        Value::Number(4.0),
        later,
        None,
        [
            range("days", [2.0; 3]),
            range("days", [2.0; 3]),
            range("days", [5.0; 3]),
        ],
    );
    rows.settle(
        &offer,
        Value::Number(1500.0),
        later,
        None,
        [
            range("USD", [1000.0; 3]),
            range("USD", [1000.0; 3]),
            range("USD", [1400.0; 3]),
        ],
    );
    (rows, t("2026-12-10T12:00:00Z"))
}

#[test]
fn the_header_pools_brier_scores_only_with_their_own_count_and_baselines() {
    let (rows, now) = mixed();
    let ledger = Ledger::from_rows(rows.0);
    let s = ledger.summary(now, 30);

    // Five forecasts scored: two replies, a stance and two numbers.
    assert_eq!((s.scored, s.shadow, s.other), (5, 5, 0));

    // The pooled score: Maya's corrected reply 0.1444, Dan's stance 0.39, Dan's reply
    // 0.0729 (stored as 0.1458). Neither number, and not Maya's first row.
    assert_eq!(s.compared, 3, "{s:?}");
    let score = s.score.expect("a pooled score");
    assert!(
        close(score, (0.1444 + 0.39 + 0.0729) / 3.0),
        "pooled {score}"
    );

    // The baselines over the same three: global (0.25 + ⅓ + 0.25) / 3, past frequency
    // (0.16 + 0.1875 + 0.25) / 3, last outcome (1 + 1 + 0.25) / 3. The best is the past
    // frequency.
    let (name, best) = s.best_baseline.clone().expect("a best baseline");
    assert_eq!(name, PAST_FREQUENCY);
    assert!(close(best, (0.16 + 0.1875 + 0.25) / 3.0), "best {best}");

    // The calibration error is over the two yes-or-no replies, not the stance.
    let pairs: Vec<(f64, bool)> = s.said_happened.clone();
    assert_eq!(pairs.len(), 2, "{pairs:?}");
    assert!(pairs.contains(&(0.62, true)) && pairs.contains(&(0.27, false)));
    assert!(s.calibration_error.is_some());
}

#[test]
fn each_row_reads_its_current_score_in_the_current_convention() {
    let (rows, _) = mixed();
    let ledger = Ledger::from_rows(rows.0);
    let row = |who: &str, template: &str| {
        ledger
            .rows()
            .into_iter()
            .find(|r| r.subject.as_str() == who && r.template.as_str() == template)
            .unwrap()
    };
    let maya = row("maya", "fx/replies-v1");
    assert_eq!(maya.corrections, 1);
    assert!(
        close(maya.score.as_ref().unwrap().as_number().unwrap(), 0.1444),
        "{maya:?}"
    );
    let dan = row("dan", "fx/replies-v1");
    assert!(
        close(dan.score.as_ref().unwrap().as_number().unwrap(), 0.0729),
        "{dan:?}"
    );
    for name in NAMES {
        assert!(
            close(dan.baselines[name].as_number().unwrap(), 0.25),
            "{name}: {dan:?}"
        );
    }
    // A pinball loss is in its own unit: 0.3 + 0.5 + 0.2 days over three levels; and
    // 60 + 250 + 270 dollars.
    let delay = row("maya", "fx/delay-v1");
    assert!(
        close(
            delay.score.as_ref().unwrap().as_number().unwrap(),
            1.0 / 3.0
        ),
        "{delay:?}"
    );
    let offer = row("dan", "fx/offer-v1");
    assert!(
        close(
            offer.score.as_ref().unwrap().as_number().unwrap(),
            580.0 / 3.0
        ),
        "{offer:?}"
    );
}

#[test]
fn with_only_numbers_scored_there_is_no_pooled_score() {
    let (rows, now) = mixed();
    let numbers: BTreeSet<ForecastId> = rows
        .0
        .iter()
        .filter_map(|r| match r {
            Row::Forecast(f) if matches!(f.question.answer, AnswerShape::Number { .. }) => {
                Some(f.id.clone())
            }
            _ => None,
        })
        .collect();
    let forecast = |r: &Row| match r {
        Row::Forecast(f) => f.id.clone(),
        Row::Resolution(r) => r.forecast.clone(),
        Row::Correction(c) => c.forecast.clone(),
        Row::Score(s) => s.forecast.clone(),
        Row::Event(_) | Row::Belief(_) => unreachable!(),
    };
    let kept: Vec<Row> = rows
        .0
        .into_iter()
        .filter(|r| numbers.contains(&forecast(r)))
        .collect();
    let ledger = Ledger::from_rows(kept);
    let s = ledger.summary(now, 30);
    assert_eq!(s.scored, 2, "{s:?}");
    assert_eq!(
        (s.compared, s.score, s.best_baseline.clone()),
        (0, None, None)
    );
    assert!(s.said_happened.is_empty());
    assert_eq!(s.calibration_error, None);
}

#[test]
fn with_nothing_scored_the_header_has_no_score_and_counts_nothing() {
    let mut rows = Rows::default();
    let sent = t("2026-12-07T10:30:00Z");
    rows.forecast(
        "fx/replies-v1",
        "maya",
        outcomes(&["yes", "no"]),
        yes(0.62),
        sent,
    );
    let ledger = Ledger::from_rows(rows.0);
    let s = ledger.summary(t("2026-12-07T11:00:00Z"), 30);
    assert_eq!((s.open, s.scored, s.compared), (1, 0, 0));
    assert_eq!((s.score, s.best_baseline.clone()), (None, None));
    assert!(s.said_happened.is_empty());
    assert_eq!(s.calibration_error, None);
}
