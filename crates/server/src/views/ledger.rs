//! The Ledger (design §09; package 2.4, sentence 5): forecasts newest first, what was
//! said beside what happened, the score beside the best baseline, calibration error,
//! correction rows, void rows with their reason, and the same rows as CSV.
//!
//! It lists the live ledger. Forecasts opened by a record that arrived late or was
//! backfilled are kept in the backtest ledger and never count toward the track record,
//! so they are not listed here. The probability shown is the one committed.
//!
//! The "Brier score" tile pools the forecasts with named outcomes only, and says how many
//! it pools; its best baseline is over the same forecasts. A pinball loss is in its own
//! question's unit, so it shows on its own row and pools with nothing. The calibration
//! error and the reliability diagram are drawn from the same rows: the forecasts with two
//! outcomes scored in the period.

use std::collections::BTreeMap;

use kernel::engine::World;
use kernel::ledger::Resolved;
use kernel::nouns::{EntityId, QuestionTemplateId, Time, Value};
use kernel::questions::{AnswerShape, Distribution};
use scoring::ledger::{
    ForecastRow, GLOBAL_BASE_RATE, LAST_OUTCOME, Ledger, PAST_FREQUENCY, Settlement, Status,
    Summary, void_named,
};
use scoring::observe::REPLY;
use serde::Serialize;
use store::Db;
use store::rusqlite::OptionalExtension;

use super::format;
use super::{Caveat, Figure, Panel, SettingLine, setting_lines};

/// The days the "Scored" tile and the score tiles look back over.
pub const PERIOD_DAYS: i64 = 30;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LedgerView {
    pub screen: &'static str,
    pub settings: Vec<SettingLine>,
    pub panels: Panels,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Panels {
    pub tiles: Panel<Tiles>,
    pub forecasts: Panel<Forecasts>,
    pub reliability: Panel<Reliability>,
    pub detection: Panel<Detection>,
    pub judge: Panel<Judge>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tile {
    pub label: String,
    pub value: String,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Tiles {
    pub tiles: Vec<Tile>,
}

/// What a forecast said, in its answer shape.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "shape", rename_all = "lowercase")]
pub enum Said {
    /// The probability of the first outcome, in percent.
    Outcomes {
        p: f64,
    },
    Number {
        lo: f64,
        hi: f64,
        unit: String,
    },
}

/// One row of the forecasts table: open, void, or a resolution or correction row.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerRow {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    pub said: Said,
    pub due: String,
    /// `open`, `void`, `yes`, `no`, `silent` or `value`.
    pub result: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome_note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub correction: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Forecasts {
    pub rows: Vec<LedgerRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Bin {
    pub stated: f64,
    pub observed: f64,
    pub n: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Reliability {
    pub note: String,
    pub bins: Vec<Bin>,
    pub caption: String,
}

/// How your choice was detected: decision forecasts come with package 4.2.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Detection {}

/// The judge's spot check comes with package 4.5.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Judge {
    pub answers: Vec<String>,
    pub figures: Vec<Figure>,
}

/// One row with what the export needs beside what the screen shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub row: LedgerRow,
    pub forecast: String,
    pub template: QuestionTemplateId,
    pub subject: EntityId,
    /// The probability of the first outcome as committed, unrounded.
    pub p: Option<f64>,
    pub due: Time,
    pub score: Option<f64>,
    pub best: Option<(String, f64)>,
    /// `open`, `void`, `resolved`, `correction` or `superseded`.
    pub kind: &'static str,
}

/// A baseline as the Ledger names it.
pub fn baseline_named(name: &str) -> String {
    match name {
        GLOBAL_BASE_RATE => "global base rate".into(),
        PAST_FREQUENCY => "past frequency".into(),
        LAST_OUTCOME => "last outcome".into(),
        other => other.replace('_', " "),
    }
}

/// What the screen knows of the world: template texts and how subjects are named.
struct Names<'w> {
    world: Option<&'w World>,
}

impl Names<'_> {
    fn subject(&self, id: &EntityId) -> String {
        let stated = self
            .world
            .and_then(|w| w.entities.get(id))
            .and_then(|e| e.stated.get("name"))
            .and_then(Value::as_text)
            .filter(|n| !n.trim().is_empty());
        match stated {
            Some(name) => name.to_owned(),
            None => format::capital(id.as_str()),
        }
    }

    fn question(&self, template: &QuestionTemplateId) -> String {
        self.world
            .and_then(|w| w.schema.questions.get(template))
            .map(|t| t.text.trim().to_owned())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| template.to_string())
    }
}

/// The source time of a record the ledger cites.
fn cited_at(db: &Db, id: &str) -> Option<Time> {
    db.read_sql(|c| {
        c.query_row("SELECT at FROM observed WHERE id = ?1", [id], |r| r.get(0))
            .optional()
    })
    .ok()
    .flatten()
    .map(Time)
}

fn said(d: &Distribution, answer: &AnswerShape) -> (Said, Option<f64>) {
    match (d, answer) {
        (Distribution::Outcomes(p), AnswerShape::Outcomes(names)) => {
            let first = names.first().and_then(|n| p.get(n)).copied().unwrap_or(0.0);
            (
                Said::Outcomes {
                    p: format::percent(first),
                },
                Some(first),
            )
        }
        (Distribution::Outcomes(p), _) => {
            let first = p.values().next().copied().unwrap_or(0.0);
            (
                Said::Outcomes {
                    p: format::percent(first),
                },
                Some(first),
            )
        }
        (Distribution::Quantiles { unit, points }, _) => {
            let near = |level: f64| {
                points
                    .iter()
                    .min_by(|a, b| (a.level - level).abs().total_cmp(&(b.level - level).abs()))
                    .map(|q| q.value)
                    .unwrap_or(0.0)
            };
            let unit = if unit.trim().is_empty() {
                "units".to_owned()
            } else {
                unit.clone()
            };
            (
                Said::Number {
                    lo: near(0.1),
                    hi: near(0.9),
                    unit,
                },
                None,
            )
        }
    }
}

/// What a value found reads as: the result mark and the words.
fn found(
    f: &ForecastRow,
    observer: Option<&str>,
    answer: &AnswerShape,
    v: &Value,
    s: &Settlement,
    db: &Db,
) -> (&'static str, String) {
    match (answer, v) {
        (AnswerShape::Outcomes(names), Value::Text(text)) => {
            let first = names.first().is_some_and(|n| n == text);
            let reply = observer == Some(REPLY);
            if first {
                let when = if reply {
                    s.cites
                        .first()
                        .and_then(|id| cited_at(db, id.as_str()))
                        .map(|at| format!(", {}", format::span(at.since(f.opened))))
                } else {
                    None
                };
                (
                    "yes",
                    format!("{}{}", format::capital(text), when.unwrap_or_default()),
                )
            } else if reply && text == "no" {
                ("silent", "No reply".into())
            } else {
                ("no", format::capital(text))
            }
        }
        (AnswerShape::Number { unit }, Value::Number(n)) => {
            ("value", format!("{n} {unit}").trim().to_owned())
        }
        (_, other) => ("value", other.to_string()),
    }
}

fn best_note(best: &Option<(String, f64)>) -> Option<String> {
    best.as_ref().map(|(name, value)| {
        format!(
            "best baseline {} ({})",
            format::score(*value, 2),
            baseline_named(name)
        )
    })
}

fn lowest(baselines: &BTreeMap<String, f64>) -> Option<(String, f64)> {
    baselines
        .iter()
        .min_by(|a, b| a.1.total_cmp(b.1))
        .map(|(n, v)| (n.clone(), *v))
}

/// Every row of the live ledger: each forecast newest first, and under a corrected one
/// the rows its correction replaced.
pub fn lines(ledger: &Ledger, world: Option<&World>, db: &Db, now: Time) -> Vec<Line> {
    let names = Names { world };
    let forecasts: BTreeMap<String, &kernel::ledger::Forecast> = ledger
        .forecasts()
        .iter()
        .map(|f| (f.id.to_string(), f))
        .collect();
    let mut out = Vec::new();
    for f in ledger.rows().into_iter().filter(|r| r.live) {
        let Some(committed) = forecasts.get(f.id.as_str()) else {
            continue;
        };
        let question = &committed.question;
        let text = format!(
            "{}: {}",
            names.subject(&f.subject),
            names.question(&f.template)
        );
        let context = (!f.shown).then(|| "below the display threshold when made".to_owned());
        let (said_view, p) = said(&f.said, &question.answer);
        let due = format::moment(f.due, now);
        let base = |result: &'static str| LedgerRow {
            text: text.clone(),
            context: context.clone(),
            said: said_view.clone(),
            due: due.clone(),
            result,
            reason: None,
            outcome: None,
            outcome_note: None,
            score: None,
            baseline: None,
            changed: None,
            correction: None,
            superseded: None,
        };
        let line = |row: LedgerRow, kind, score: Option<f64>, best: Option<(String, f64)>| Line {
            row,
            forecast: f.id.to_string(),
            template: f.template.clone(),
            subject: f.subject.clone(),
            p,
            due: f.due,
            score,
            best,
            kind,
        };
        match &f.status {
            Status::Open => out.push(line(base("open"), "open", None, None)),
            Status::Void(reason) => {
                let mut row = base("void");
                row.reason = Some(void_named(reason));
                out.push(line(row, "void", None, None));
            }
            Status::Value(_) => {
                let rows = ledger.settlements(&f.id);
                for (i, s) in rows.iter().enumerate().rev() {
                    let current = i + 1 == rows.len();
                    let score = ledger.score_of(&s.id);
                    let best = score.and_then(|s| lowest(&s.baselines));
                    let kind = match (current, s.replaces.is_some()) {
                        (false, _) => "superseded",
                        (true, true) => "correction",
                        (true, false) => "resolved",
                    };
                    let mut row = match &s.found {
                        Resolved::Value(v) => {
                            let (result, outcome) =
                                found(&f, question.observer.as_deref(), &question.answer, v, s, db);
                            let mut row = base(result);
                            row.outcome = Some(outcome);
                            row.score = Some(
                                score
                                    .map(|s| format::score(s.value, 2))
                                    .unwrap_or_else(|| "not scored".into()),
                            );
                            row.baseline = best_note(&best);
                            row
                        }
                        Resolved::Void(reason) => {
                            let mut row = base("void");
                            row.reason = Some(format!(
                                "{}, replaced by the correction above",
                                void_named(reason)
                            ));
                            out.push(line(row, kind, None, None));
                            continue;
                        }
                    };
                    match kind {
                        "correction" => {
                            row.correction = Some(true);
                            row.outcome_note =
                                Some(format!("found {}", format::moment(s.recorded_at, now)));
                            row.changed = Some("replaces the row below in every score".into());
                        }
                        "superseded" => {
                            row.superseded = Some(true);
                            row.outcome_note = Some(format!(
                                "first recorded {}",
                                format::moment(s.recorded_at, now)
                            ));
                            row.changed = Some("kept, no longer scored".into());
                        }
                        _ => row.changed = Some("none".into()),
                    }
                    out.push(line(row, kind, score.map(|s| s.value), best));
                }
            }
        }
    }
    out
}

/// `1 forecast`, `3 forecasts`.
fn forecasts(n: usize) -> String {
    format!(
        "{} {}",
        format::count(n),
        if n == 1 { "forecast" } else { "forecasts" }
    )
}

fn tiles(ledger: &Ledger, s: &Summary, now: Time) -> Tiles {
    if !ledger.forecasts().iter().any(scoring::ledger::is_live) {
        return Tiles { tiles: Vec::new() };
    }
    let none = || "none yet".to_owned();
    Tiles {
        tiles: vec![
            Tile {
                label: "Open forecasts".into(),
                value: format::count(s.open),
                note: match s.next_due {
                    Some(due) => format!("next due {}", format::moment(due, now)),
                    None => "none waiting for an answer".into(),
                },
            },
            Tile {
                label: format!("Scored, last {PERIOD_DAYS} days"),
                value: format::count(s.scored),
                note: format!("{} shadow, {} other", s.shadow, s.other),
            },
            Tile {
                label: "Brier score".into(),
                value: s.score.map(|v| format::score(v, 3)).unwrap_or_else(none),
                note: match (&s.score, &s.best_baseline) {
                    (Some(_), Some((name, value))) => format!(
                        "{} with named outcomes · best baseline {} ({}) · lower is better",
                        forecasts(s.compared),
                        format::score(*value, 3),
                        baseline_named(name)
                    ),
                    (Some(_), None) => format!(
                        "{} with named outcomes · no baseline on these forecasts · lower is better",
                        forecasts(s.compared)
                    ),
                    (None, _) if s.scored == 0 => {
                        format!("nothing scored in the last {PERIOD_DAYS} days")
                    }
                    (None, _) => format!(
                        "no forecast with named outcomes scored in the last {PERIOD_DAYS} days"
                    ),
                },
            },
            Tile {
                label: "Calibration error".into(),
                value: s
                    .calibration_error
                    .map(|v| format::score(v, 2))
                    .unwrap_or_else(none),
                note: match s.calibration_error {
                    Some(_) => {
                        let n = s.said_happened.len();
                        format!(
                            "over the {} scored {} with two outcomes",
                            format::count(n),
                            if n == 1 { "forecast" } else { "forecasts" }
                        )
                    }
                    None => "needs scored forecasts with two outcomes".into(),
                },
            },
        ],
    }
}

/// The forecasts the calibration error is computed from, in ten bins of what was said.
fn reliability(said_happened: &[(f64, bool)]) -> Reliability {
    let mut bins: [(f64, usize, usize); 10] = [(0.0, 0, 0); 10];
    for &(p, yes) in said_happened {
        let i = ((p * 10.0).floor() as usize).min(9);
        bins[i].0 += p;
        bins[i].1 += 1;
        bins[i].2 += usize::from(yes);
    }
    let bins: Vec<Bin> = bins
        .iter()
        .filter(|(_, n, _)| *n > 0)
        .map(|(sum, n, yes)| Bin {
            stated: (sum / *n as f64 * 100.0).round(),
            observed: (*yes as f64 / *n as f64 * 100.0).round(),
            n: *n,
        })
        .collect();
    if bins.is_empty() {
        return Reliability {
            note: format!("no forecast with two outcomes scored in the last {PERIOD_DAYS} days"),
            bins,
            caption: "Points appear once forecasts with two outcomes are scored.".into(),
        };
    }
    let n: usize = bins.iter().map(|b| b.n).sum();
    let list = |f: fn(&Bin) -> f64| {
        bins.iter()
            .map(|b| format!("{}%", f(b)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Reliability {
        note: format!(
            "{} forecasts, {} {}",
            format::count(n),
            bins.len(),
            if bins.len() == 1 { "bin" } else { "bins" }
        ),
        caption: format!(
            "A point on the diagonal means that stated probability came true that often. \
             Bins: {} observed for {} stated.",
            list(|b| b.observed),
            list(|b| b.stated)
        ),
        bins,
    }
}

/// The Ledger as of `now`. `stale` names the sources whose silence cannot settle yet.
pub fn view(db: &Db, now: Time, stale: &[String]) -> Result<LedgerView, String> {
    let ledger = Ledger::read(db, now).map_err(|e| e.0)?;
    let world = crate::wire::world(db).ok();
    let lines = lines(&ledger, world.as_ref(), db, now);
    let summary = ledger.summary(now, PERIOD_DAYS);
    let settings = std::fs::read_to_string(db.root().join(crate::folder::SETTINGS_FILE))
        .map(|text| setting_lines(&text, |k| k.starts_with("working_hours.")))
        .unwrap_or_default();
    let caveat = (!stale.is_empty() && !lines.is_empty()).then(|| Caveat {
        kind: "stale",
        text: format!(
            "{} {} nothing new lately. A silence {} could have carried is not settled until {} up.",
            stale.join(", "),
            if stale.len() == 1 { "has" } else { "have" },
            if stale.len() == 1 { "it" } else { "they" },
            if stale.len() == 1 {
                "it catches"
            } else {
                "they catch"
            },
        ),
    });
    Ok(LedgerView {
        screen: "ledger",
        settings,
        panels: Panels {
            tiles: Panel::ready(tiles(&ledger, &summary, now)),
            reliability: Panel::ready(reliability(&summary.said_happened)),
            forecasts: Panel::Ready {
                caveat,
                data: Forecasts {
                    rows: lines.into_iter().map(|l| l.row).collect(),
                },
            },
            detection: Panel::ready(Detection::default()),
            judge: Panel::ready(Judge::default()),
        },
    })
}

fn cell(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// The live ledger's rows as CSV: one line per row of the screen, with the committed
/// probability, the due time and the scores unrounded.
pub fn csv(db: &Db, now: Time) -> Result<String, String> {
    let ledger = Ledger::read(db, now).map_err(|e| e.0)?;
    let world = crate::wire::world(db).ok();
    let mut out = String::from(
        "forecast,question,subject,template,said,due,row,result,outcome,score,best_baseline,best_baseline_score,changed\n",
    );
    for l in lines(&ledger, world.as_ref(), db, now) {
        let said = match (&l.p, &l.row.said) {
            (Some(p), _) => p.to_string(),
            (None, Said::Number { lo, hi, unit }) => format!("{lo} to {hi} {unit}"),
            (None, Said::Outcomes { p }) => (p / 100.0).to_string(),
        };
        let outcome = match l.kind {
            "void" => l.row.reason.clone().unwrap_or_default(),
            _ => l.row.outcome.clone().unwrap_or_default(),
        };
        let fields = [
            l.forecast.clone(),
            l.row.text.clone(),
            l.subject.to_string(),
            l.template.to_string(),
            said,
            l.due.to_string(),
            l.kind.to_owned(),
            l.row.result.to_owned(),
            outcome,
            l.score.map(|s| s.to_string()).unwrap_or_default(),
            l.best
                .as_ref()
                .map(|(n, _)| baseline_named(n))
                .unwrap_or_default(),
            l.best
                .as_ref()
                .map(|(_, v)| v.to_string())
                .unwrap_or_default(),
            l.row.changed.clone().unwrap_or_default(),
        ];
        out.push_str(&fields.iter().map(|f| cell(f)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    Ok(out)
}
