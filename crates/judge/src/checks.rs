//! Spot checks (Build 5; design §08 "What the judge may settle"): one judged settlement in
//! twenty is put to you. You name the outcome you read in the reply; the judge's
//! agreement with you is kept per rubric version, and once a version agrees with you less
//! than 85% of the time it stops settling, and stays stopped until the rubric is revised.
//! A revision is a new version, and its count starts again.
//!
//! The judge keeps its own tables beside the store's (`judge_*`). They hold no text from
//! a record: a check names the reply's record, and its text is read from memory when the
//! check is shown, so erasing a person leaves nothing of theirs here but ids.

use kernel::api::{Cut, LogId, Row, Store};
use kernel::ledger::{Resolved, SettledBy};
use kernel::nouns::{Time, Value};
use serde::{Deserialize, Serialize};
use store::Db;
use store::rusqlite::{OptionalExtension, params};

use crate::JudgeError;
use crate::rubric::{Meaning, Rubric};

/// One judged settlement in this many is put to you.
pub const EVERY: u64 = 20;

/// A rubric version that agrees with you less often than this stops settling.
pub const AGREE: f64 = 0.85;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS judge_rubrics (
    rubric TEXT NOT NULL,
    version INTEGER NOT NULL,
    about TEXT NOT NULL,
    outcomes TEXT NOT NULL CHECK (json_valid(outcomes)),
    PRIMARY KEY (rubric, version)
) STRICT;

CREATE TABLE IF NOT EXISTS judge_judgements (
    rubric TEXT NOT NULL,
    record TEXT NOT NULL,
    version INTEGER NOT NULL,
    outcome TEXT NOT NULL,
    judged_at INTEGER NOT NULL,
    PRIMARY KEY (rubric, record)
) STRICT;

CREATE TABLE IF NOT EXISTS judge_checks (
    id TEXT PRIMARY KEY,
    forecast TEXT NOT NULL,
    rubric TEXT NOT NULL,
    version INTEGER NOT NULL,
    n INTEGER NOT NULL,
    record TEXT NOT NULL,
    outcome TEXT NOT NULL,
    put INTEGER NOT NULL CHECK (put IN (0, 1)),
    said TEXT,
    answered_at INTEGER,
    recorded_at INTEGER NOT NULL,
    UNIQUE (rubric, version, n)
) STRICT;

CREATE TABLE IF NOT EXISTS judge_stops (
    rubric TEXT NOT NULL,
    version INTEGER NOT NULL,
    stopped_at INTEGER NOT NULL,
    PRIMARY KEY (rubric, version)
) STRICT;
";

/// Make the judge's tables if this data folder lacks them.
pub fn make(db: &Db) -> Result<(), JudgeError> {
    Ok(db.write_sql(|tx| tx.execute_batch(SCHEMA))?)
}

/// One judged settlement, and what you said of it if it was put to you.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Check {
    /// The ledger row that settled it: a resolution or a correction.
    pub id: String,
    pub forecast: String,
    pub rubric: String,
    pub version: u32,
    /// Its place among the settlements of this rubric version, from 1.
    pub n: u64,
    /// The reply the judge read.
    pub record: String,
    /// What the judge read in it.
    pub outcome: String,
    pub put: bool,
    pub said: Option<String>,
    pub answered_at: Option<Time>,
    pub recorded_at: Time,
}

/// How often a rubric version agrees with you, over the checks you answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Agreement {
    pub rubric: String,
    pub version: u32,
    pub answered: u64,
    pub agreed: u64,
    /// Agreed over answered; none before the first answer.
    pub rate: Option<f64>,
    /// It agreed with you less than 85% of the time after one of your answers: it
    /// settles nothing until it is revised.
    pub stopped: bool,
}

/// A rubric version as it was first registered here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Held {
    pub rubric: String,
    pub version: u32,
    pub about: String,
    pub outcomes: Vec<Meaning>,
}

/// Keep each rubric version as it reads. A version already held with other wording is
/// refused: a change to a rubric is a new version.
pub fn hold_rubrics(db: &Db, rubrics: &[Rubric]) -> Result<(), JudgeError> {
    for r in rubrics {
        let outcomes = serde_json::to_string(&r.outcomes).expect("meanings serialize");
        let held = rubric(db, &r.rubric, r.version)?;
        match held {
            Some(h) if h.about != r.about || h.outcomes != r.outcomes => {
                return Err(JudgeError::Rubric(vec![format!(
                    "{} version {} is held with other wording; a change is a new version",
                    r.rubric, r.version
                )]));
            }
            Some(_) => {}
            None => {
                db.write_sql(|tx| {
                    tx.execute(
                        "INSERT INTO judge_rubrics (rubric, version, about, outcomes)
                         VALUES (?1, ?2, ?3, ?4)",
                        params![r.rubric, r.version, r.about, outcomes],
                    )
                })?;
            }
        }
    }
    Ok(())
}

/// A rubric version held here.
pub fn rubric(db: &Db, name: &str, version: u32) -> Result<Option<Held>, JudgeError> {
    let row: Option<(String, String)> = db.read_sql(|c| {
        c.query_row(
            "SELECT about, outcomes FROM judge_rubrics WHERE rubric = ?1 AND version = ?2",
            params![name, version],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
    })?;
    Ok(row.map(|(about, outcomes)| Held {
        rubric: name.to_owned(),
        version,
        about,
        outcomes: serde_json::from_str(&outcomes).unwrap_or_default(),
    }))
}

/// Every rubric version held here, by name and version.
pub fn rubrics(db: &Db) -> Result<Vec<Held>, JudgeError> {
    let rows: Vec<(String, u32)> = db.read_sql(|c| {
        let mut q =
            c.prepare("SELECT rubric, version FROM judge_rubrics ORDER BY rubric, version")?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
    })?;
    let mut out = Vec::new();
    for (name, version) in rows {
        out.extend(rubric(db, &name, version)?);
    }
    Ok(out)
}

/// The judgement already made of a reply under a rubric, and the version that made it.
/// The first judgement stands: a revision reads replies not yet read.
pub fn judged(db: &Db, rubric: &str, record: &str) -> Result<Option<(u32, String)>, JudgeError> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT version, outcome FROM judge_judgements WHERE rubric = ?1 AND record = ?2",
            params![rubric, record],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
    })?)
}

pub(crate) fn keep_judgement(
    db: &Db,
    rubric: &Rubric,
    record: &str,
    outcome: &str,
    at: Time,
) -> Result<(), JudgeError> {
    db.write_sql(|tx| {
        tx.execute(
            "INSERT OR IGNORE INTO judge_judgements (rubric, record, version, outcome, judged_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![rubric.rubric, record, rubric.version, outcome, at.0],
        )
    })?;
    Ok(())
}

/// Number the judged settlements in the ledger as of `as_of` that are not numbered yet,
/// per rubric version, and put one in twenty to you: the first, the twenty-first, and so
/// on. Returns the checks this put.
pub fn put(db: &Db, as_of: Time) -> Result<Vec<Check>, JudgeError> {
    let names: Vec<String> = rubrics(db)?.into_iter().map(|h| h.rubric).collect();
    let rows = db.read(LogId::Ledger, &Cut { recorded_at: as_of })?.rows;
    let mut found = Vec::new();
    for row in rows {
        let (id, forecast, settled, by, cites, at) = match row {
            Row::Resolution(r) => (r.id, r.forecast, r.found, r.by, r.cites, r.recorded_at),
            Row::Correction(c) => (c.id, c.forecast, c.found, c.by, c.cites, c.recorded_at),
            _ => continue,
        };
        let SettledBy::Observer(name) = by else {
            continue;
        };
        let (Resolved::Value(Value::Text(outcome)), Some(record)) = (settled, cites.first()) else {
            continue;
        };
        if names.contains(&name) {
            found.push((id, forecast, name, outcome, record.0.clone(), at));
        }
    }
    let mut put = Vec::new();
    for (id, forecast, name, outcome, record, at) in found {
        let numbered: bool = db.read_sql(|c| {
            c.query_row(
                "SELECT EXISTS (SELECT 1 FROM judge_checks WHERE id = ?1)",
                [&id],
                |r| r.get(0),
            )
        })?;
        if numbered {
            continue;
        }
        let Some((version, _)) = judged(db, &name, &record)? else {
            continue; // not read by this judge
        };
        let check = db.write_sql(|tx| {
            let n: i64 = tx.query_row(
                "SELECT COALESCE(MAX(n), 0) + 1 FROM judge_checks WHERE rubric = ?1 AND version = ?2",
                params![name, version],
                |r| r.get(0),
            )?;
            let is_put = (n - 1) % EVERY as i64 == 0;
            tx.execute(
                "INSERT INTO judge_checks
                 (id, forecast, rubric, version, n, record, outcome, put, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![id, forecast.0, name, version, n, record, outcome, is_put, at.0],
            )?;
            Ok(Check {
                id: id.clone(),
                forecast: forecast.0.clone(),
                rubric: name.clone(),
                version,
                n: n as u64,
                record: record.clone(),
                outcome: outcome.clone(),
                put: is_put,
                said: None,
                answered_at: None,
                recorded_at: at,
            })
        })?;
        if check.put {
            put.push(check);
        }
    }
    Ok(put)
}

const CHECK: &str =
    "SELECT id, forecast, rubric, version, n, record, outcome, put, said, answered_at,
                            recorded_at FROM judge_checks";

fn check_from(r: &store::rusqlite::Row) -> store::rusqlite::Result<Check> {
    Ok(Check {
        id: r.get(0)?,
        forecast: r.get(1)?,
        rubric: r.get(2)?,
        version: r.get(3)?,
        n: r.get::<_, i64>(4)? as u64,
        record: r.get(5)?,
        outcome: r.get(6)?,
        put: r.get::<_, i64>(7)? == 1,
        said: r.get(8)?,
        answered_at: r.get::<_, Option<i64>>(9)?.map(Time),
        recorded_at: Time(r.get(10)?),
    })
}

/// One check by its id.
pub fn check(db: &Db, id: &str) -> Result<Option<Check>, JudgeError> {
    Ok(db.read_sql(|c| {
        c.query_row(&format!("{CHECK} WHERE id = ?1"), [id], check_from)
            .optional()
    })?)
}

/// The checks put to you and not yet answered, oldest first.
pub fn pending(db: &Db) -> Result<Vec<Check>, JudgeError> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(&format!(
            "{CHECK} WHERE put = 1 AND said IS NULL ORDER BY recorded_at, rubric, version, n"
        ))?;
        q.query_map([], check_from)?.collect()
    })?)
}

/// Answer a check with the outcome you read in the reply. It must be one of the rubric
/// version's outcomes, and a check is answered once.
pub fn answer(db: &Db, id: &str, said: &str, now: Time) -> Result<Check, JudgeError> {
    let Some(c) = check(db, id)? else {
        return Err(JudgeError::Invalid(format!("no check {id}")));
    };
    if !c.put {
        return Err(JudgeError::Invalid(format!(
            "check {id} was not put to you"
        )));
    }
    if c.said.is_some() {
        return Err(JudgeError::Invalid(format!(
            "check {id} is answered already"
        )));
    }
    let outcomes = rubric(db, &c.rubric, c.version)?
        .map(|h| h.outcomes)
        .unwrap_or_default();
    if !outcomes.iter().any(|m| m.outcome == said) {
        return Err(JudgeError::Invalid(format!(
            "`{said}` is not an outcome of {} version {}",
            c.rubric, c.version
        )));
    }
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE judge_checks SET said = ?2, answered_at = ?3 WHERE id = ?1 AND said IS NULL",
            params![id, said, now.0],
        )
    })?;
    let a = agreement(db, &c.rubric, c.version)?;
    if a.rate.is_some_and(|r| r < AGREE) {
        db.write_sql(|tx| {
            tx.execute(
                "INSERT OR IGNORE INTO judge_stops (rubric, version, stopped_at) VALUES (?1, ?2, ?3)",
                params![c.rubric, c.version, now.0],
            )
        })?;
    }
    Ok(Check {
        said: Some(said.to_owned()),
        answered_at: Some(now),
        ..c
    })
}

/// How often a rubric version agrees with you.
pub fn agreement(db: &Db, rubric: &str, version: u32) -> Result<Agreement, JudgeError> {
    let (answered, agreed, stopped): (i64, i64, bool) = db.read_sql(|c| {
        c.query_row(
            "SELECT COUNT(*), COALESCE(SUM(said = outcome), 0),
                    EXISTS (SELECT 1 FROM judge_stops WHERE rubric = ?1 AND version = ?2)
             FROM judge_checks WHERE rubric = ?1 AND version = ?2 AND said IS NOT NULL",
            params![rubric, version],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
    })?;
    let (answered, agreed) = (answered as u64, agreed as u64);
    Ok(Agreement {
        rubric: rubric.to_owned(),
        version,
        answered,
        agreed,
        rate: (answered > 0).then(|| agreed as f64 / answered as f64),
        stopped,
    })
}
