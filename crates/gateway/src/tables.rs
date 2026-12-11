//! The gateway's own tables in the data folder's database, reached through the store's
//! `read_sql` and `write_sql`: the response cache (Build 4), the call log (Build 6) and
//! the checks of bulk calls against the strong tier (Build 11).
//!
//! The log holds no prompt text and no reply text: a key, names, numbers and outcomes.
//! The cache holds reply text, because a replay must read what the run read.

use kernel::api::StoreError;
use store::Db;
use store::rusqlite::{OptionalExtension, params};

use crate::settings::Money;

const TABLES: &str = "
CREATE TABLE IF NOT EXISTS gateway_cache (
    key TEXT PRIMARY KEY,
    prompt TEXT NOT NULL,
    model TEXT NOT NULL,
    seed INTEGER NOT NULL,
    text TEXT NOT NULL,
    finish_reason TEXT NOT NULL,
    stored_at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS gateway_calls (
    seq INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    key TEXT NOT NULL,
    prompt TEXT NOT NULL,
    kind TEXT NOT NULL,
    tier TEXT NOT NULL,
    endpoint TEXT,
    model TEXT,
    seed INTEGER NOT NULL,
    rule TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    batch INTEGER NOT NULL CHECK (batch IN (0, 1)),
    outcome TEXT NOT NULL,
    detail TEXT,
    reserved INTEGER NOT NULL,
    cost INTEGER NOT NULL,
    input_tokens INTEGER,
    output_tokens INTEGER
) STRICT;

CREATE TABLE IF NOT EXISTS gateway_checks (
    seq INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    small TEXT NOT NULL,
    strong TEXT NOT NULL,
    agree INTEGER CHECK (agree IN (0, 1))
) STRICT;
";

pub(crate) fn create(db: &Db) -> Result<(), StoreError> {
    db.write_sql(|tx| tx.execute_batch(TABLES))
}

/// One row of the call log: one attempt, hit, replay or refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogRow {
    pub seq: i64,
    /// Seconds since 1970.
    pub at: i64,
    /// The cache key; empty when the call was refused before it had one.
    pub key: String,
    /// `name@version`.
    pub prompt: String,
    pub kind: String,
    pub tier: String,
    pub endpoint: Option<String>,
    pub model: Option<String>,
    pub seed: u64,
    /// The prompt's rule: `personal` or `work`.
    pub rule: String,
    /// 1, or 2 for the retry.
    pub attempt: u32,
    pub batch: bool,
    /// `stored`, `used stored`, `hit`, `failed`, `replayed`, `replay missed`, or
    /// `refused: …`.
    pub outcome: String,
    /// Why it failed or was refused, in words that hold no prompt or reply text.
    pub detail: Option<String>,
    pub reserved: Money,
    pub cost: Money,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

pub(crate) fn log(db: &Db, row: &LogRow) -> Result<(), StoreError> {
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO gateway_calls (at, key, prompt, kind, tier, endpoint, model, seed, rule,
                 attempt, batch, outcome, detail, reserved, cost, input_tokens, output_tokens)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                row.at,
                row.key,
                row.prompt,
                row.kind,
                row.tier,
                row.endpoint,
                row.model,
                row.seed as i64,
                row.rule,
                row.attempt,
                row.batch,
                row.outcome,
                row.detail,
                row.reserved.0 as i64,
                row.cost.0 as i64,
                row.input_tokens.map(|t| t as i64),
                row.output_tokens.map(|t| t as i64),
            ],
        )
        .map(|_| ())
    })
}

pub(crate) fn read_log(db: &Db) -> Result<Vec<LogRow>, StoreError> {
    db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT seq, at, key, prompt, kind, tier, endpoint, model, seed, rule, attempt,
                    batch, outcome, detail, reserved, cost, input_tokens, output_tokens
             FROM gateway_calls ORDER BY seq",
        )?;
        let rows = q.query_map([], |r| {
            Ok(LogRow {
                seq: r.get(0)?,
                at: r.get(1)?,
                key: r.get(2)?,
                prompt: r.get(3)?,
                kind: r.get(4)?,
                tier: r.get(5)?,
                endpoint: r.get(6)?,
                model: r.get(7)?,
                seed: r.get::<_, i64>(8)? as u64,
                rule: r.get(9)?,
                attempt: r.get(10)?,
                batch: r.get(11)?,
                outcome: r.get(12)?,
                detail: r.get(13)?,
                reserved: Money(r.get::<_, i64>(14)? as u64),
                cost: Money(r.get::<_, i64>(15)? as u64),
                input_tokens: r.get::<_, Option<i64>>(16)?.map(|t| t as u64),
                output_tokens: r.get::<_, Option<i64>>(17)?.map(|t| t as u64),
            })
        })?;
        rows.collect()
    })
}

/// What every logged call has cost.
pub(crate) fn spent(db: &Db) -> Result<Money, StoreError> {
    db.read_sql(|c| {
        c.query_row(
            "SELECT coalesce(sum(cost), 0) FROM gateway_calls",
            [],
            |r| r.get::<_, i64>(0),
        )
    })
    .map(|m| Money(m as u64))
}

pub(crate) fn cached(db: &Db, key: &str) -> Result<Option<String>, StoreError> {
    db.read_sql(|c| {
        c.query_row(
            "SELECT text FROM gateway_cache WHERE key = ?1",
            [key],
            |r| r.get(0),
        )
        .optional()
    })
}

/// A reply to keep under its key.
pub(crate) struct Entry<'a> {
    pub key: &'a str,
    pub prompt: &'a str,
    pub model: &'a str,
    pub seed: u64,
    pub text: &'a str,
    pub finish_reason: &'a str,
    pub at: i64,
}

/// Keep a reply under its key unless one is kept already, and return the one kept and
/// whether it is this one: the first stored response wins. With `last_wins` (the first
/// wording) it replaces any reply already kept.
pub(crate) fn store(db: &Db, e: &Entry, last_wins: bool) -> Result<(String, bool), StoreError> {
    let verb = if last_wins {
        "INSERT OR REPLACE"
    } else {
        "INSERT OR IGNORE"
    };
    db.write_sql(|tx| {
        let added = tx.execute(
            &format!(
                "{verb} INTO gateway_cache (key, prompt, model, seed, text, finish_reason, stored_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)"
            ),
            params![e.key, e.prompt, e.model, e.seed as i64, e.text, e.finish_reason, e.at],
        )? == 1;
        let kept = tx.query_row("SELECT text FROM gateway_cache WHERE key = ?1", [e.key], |r| r.get(0))?;
        Ok((kept, added))
    })
}

/// A bulk call checked against the strong tier: both keys, and whether the two replies
/// were the same value. `None` when the strong call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRow {
    pub seq: i64,
    pub at: i64,
    pub small: String,
    pub strong: String,
    pub agree: Option<bool>,
}

pub(crate) fn add_check(
    db: &Db,
    at: i64,
    small: &str,
    strong: &str,
    agree: Option<bool>,
) -> Result<(), StoreError> {
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO gateway_checks (at, small, strong, agree) VALUES (?1, ?2, ?3, ?4)",
            params![at, small, strong, agree],
        )
        .map(|_| ())
    })
}

pub(crate) fn read_checks(db: &Db) -> Result<Vec<CheckRow>, StoreError> {
    db.read_sql(|c| {
        let mut q =
            c.prepare("SELECT seq, at, small, strong, agree FROM gateway_checks ORDER BY seq")?;
        let rows = q.query_map([], |r| {
            Ok(CheckRow {
                seq: r.get(0)?,
                at: r.get(1)?,
                small: r.get(2)?,
                strong: r.get(3)?,
                agree: r.get(4)?,
            })
        })?;
        rows.collect()
    })
}
