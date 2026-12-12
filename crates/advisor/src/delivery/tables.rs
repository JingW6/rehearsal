//! Delivery's own tables: the nudge records (design §04, "Nudge": a situation or check-in,
//! delivered at, batch, how it closed), the batches that ran, the check-ins, and the links
//! between action items and situations. They hold ids, times, states, the templates' own
//! words and your answers. No text of a source's record is copied here.

use kernel::nouns::Time;
use store::Db;
use store::rusqlite::{self, OptionalExtension, params};

use super::{CheckIn, Nudge, NudgeKind, NudgeState};
use crate::situations::{Error, Result};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS delivery_nudges (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    of TEXT NOT NULL,
    ready_at INTEGER NOT NULL,
    due INTEGER NOT NULL,
    counts INTEGER NOT NULL,
    eligible INTEGER NOT NULL,
    state TEXT NOT NULL,
    delivered_at INTEGER,
    batch INTEGER,
    grouped INTEGER NOT NULL,
    closed_at INTEGER,
    made_at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS delivery_nudges_state ON delivery_nudges (state, due);

CREATE TABLE IF NOT EXISTS delivery_batches (
    slot INTEGER PRIMARY KEY,
    ran_at INTEGER NOT NULL,
    delivered INTEGER NOT NULL,
    grouped INTEGER NOT NULL,
    later INTEGER NOT NULL,
    notified INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS delivery_checkins (
    id TEXT PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL,
    trigger TEXT,
    subject TEXT,
    state TEXT NOT NULL,
    fires_at INTEGER NOT NULL,
    due INTEGER NOT NULL,
    body TEXT NOT NULL CHECK (json_valid(body))
) STRICT;
CREATE INDEX IF NOT EXISTS delivery_checkins_state ON delivery_checkins (state);

CREATE TABLE IF NOT EXISTS delivery_links (
    key TEXT PRIMARY KEY,
    item TEXT NOT NULL,
    situation TEXT,
    event TEXT,
    ended_event TEXT,
    at INTEGER NOT NULL
) STRICT;
";

const TABLES: &str =
    "('delivery_nudges', 'delivery_batches', 'delivery_checkins', 'delivery_links')";

pub(super) fn present(db: &Db) -> Result<bool> {
    Ok(db.read_sql(|c| {
        c.query_row(
            &format!(
                "SELECT count(*) = 4 FROM sqlite_schema WHERE type = 'table' AND name IN {TABLES}"
            ),
            [],
            |r| r.get(0),
        )
    })?)
}

pub(super) fn make(db: &Db) -> Result<()> {
    if !present(db)? {
        db.write_sql(|tx| tx.execute_batch(SCHEMA))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Nudges

const NUDGE_COLUMNS: &str = "id, kind, of, ready_at, due, counts, eligible, state, delivered_at, batch, grouped, \
     closed_at, made_at";

fn nudge(r: &rusqlite::Row<'_>) -> rusqlite::Result<Nudge> {
    let kind: String = r.get(1)?;
    let state: String = r.get(7)?;
    Ok(Nudge {
        id: r.get(0)?,
        kind: NudgeKind::parse(&kind).unwrap_or(NudgeKind::Situation),
        of: r.get(2)?,
        ready_at: Time(r.get(3)?),
        due: Time(r.get(4)?),
        counts: r.get(5)?,
        eligible: r.get(6)?,
        state: NudgeState::parse(&state).unwrap_or(NudgeState::Waiting),
        delivered_at: r.get::<_, Option<i64>>(8)?.map(Time),
        batch: r.get::<_, Option<i64>>(9)?.map(Time),
        grouped: r.get(10)?,
        closed_at: r.get::<_, Option<i64>>(11)?.map(Time),
        made_at: Time(r.get(12)?),
    })
}

pub(super) fn nudges(db: &Db, state: Option<NudgeState>) -> Result<Vec<Nudge>> {
    Ok(db.read_sql(|c| {
        let (filter, arg) = match state {
            Some(s) => ("WHERE state = ?1", s.name()),
            None => ("WHERE ?1 = ?1", ""),
        };
        let mut q = c.prepare(&format!(
            "SELECT {NUDGE_COLUMNS} FROM delivery_nudges {filter} ORDER BY due, ready_at, id"
        ))?;
        q.query_map([arg], nudge)?.collect()
    })?)
}

pub(super) fn nudge_of(db: &Db, id: &str) -> Result<Option<Nudge>> {
    Ok(db.read_sql(|c| {
        c.query_row(
            &format!("SELECT {NUDGE_COLUMNS} FROM delivery_nudges WHERE id = ?1"),
            [id],
            nudge,
        )
        .optional()
    })?)
}

/// Queue a nudge. One already queued is left as it is.
pub(super) fn queue(db: &Db, n: &Nudge) -> Result<bool> {
    Ok(db.write_sql(|tx| {
        tx.execute(
            "INSERT OR IGNORE INTO delivery_nudges
                 (id, kind, of, ready_at, due, counts, eligible, state, delivered_at, batch,
                  grouped, closed_at, made_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, NULL, 0, NULL, ?9)",
            params![
                n.id,
                n.kind.name(),
                n.of,
                n.ready_at.0,
                n.due.0,
                n.counts,
                n.eligible,
                n.state.name(),
                n.made_at.0
            ],
        )
    })? == 1)
}

pub(super) fn set_eligible(db: &Db, id: &str, eligible: bool, counts: bool) -> Result<()> {
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE delivery_nudges SET eligible = ?2, counts = ?3 WHERE id = ?1",
            params![id, eligible, counts],
        )
    })?;
    Ok(())
}

pub(super) fn close(db: &Db, id: &str, state: NudgeState, at: Time) -> Result<()> {
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE delivery_nudges SET state = ?2, closed_at = ?3 WHERE id = ?1",
            params![id, state.name(), at.0],
        )
    })?;
    Ok(())
}

pub(super) fn delivered(db: &Db, id: &str, at: Time, slot: Time, grouped: bool) -> Result<()> {
    db.write_sql(|tx| {
        tx.execute(
            "UPDATE delivery_nudges SET state = 'delivered', delivered_at = ?2, batch = ?3,
                 grouped = ?4
             WHERE id = ?1",
            params![id, at.0, slot.0, grouped],
        )
    })?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Batches

pub(super) fn last_batch(db: &Db) -> Result<Option<Time>> {
    Ok(db
        .read_sql(|c| {
            c.query_row("SELECT max(slot) FROM delivery_batches", [], |r| {
                r.get::<_, Option<i64>>(0)
            })
        })?
        .map(Time))
}

pub(super) struct BatchRow {
    pub slot: Time,
    pub ran_at: Time,
    pub delivered: usize,
    pub grouped: usize,
    pub later: usize,
    pub notified: bool,
}

pub(super) fn batch(db: &Db, b: &BatchRow) -> Result<()> {
    db.write_sql(|tx| {
        tx.execute(
            "INSERT OR REPLACE INTO delivery_batches
                 (slot, ran_at, delivered, grouped, later, notified)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                b.slot.0,
                b.ran_at.0,
                b.delivered as i64,
                b.grouped as i64,
                b.later as i64,
                b.notified
            ],
        )
    })?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Check-ins

fn body(text: String) -> rusqlite::Result<CheckIn> {
    serde_json::from_str(&text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub(super) fn checkins(db: &Db) -> Result<Vec<CheckIn>> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare("SELECT body FROM delivery_checkins ORDER BY fires_at, id")?;
        q.query_map([], |r| body(r.get(0)?))?.collect()
    })?)
}

pub(super) fn checkin(db: &Db, id: &str) -> Result<Option<CheckIn>> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT body FROM delivery_checkins WHERE id = ?1",
            [id],
            |r| body(r.get(0)?),
        )
        .optional()
    })?)
}

pub(super) fn has_key(db: &Db, key: &str) -> Result<bool> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) > 0 FROM delivery_checkins WHERE key = ?1",
            [key],
            |r| r.get(0),
        )
    })?)
}

/// Store a check-in: a new one under its key, or a change to one stored.
pub(super) fn save_checkin(db: &Db, c: &CheckIn) -> Result<()> {
    let text = serde_json::to_string(c).map_err(|e| Error::Store(e.to_string()))?;
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO delivery_checkins
                 (id, key, kind, trigger, subject, state, fires_at, due, body)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (id) DO UPDATE SET state = ?6, body = ?9",
            params![
                c.id,
                c.key,
                c.kind.name(),
                c.trigger,
                c.subject.as_ref().map(|s| s.as_str().to_owned()),
                c.state.name(),
                c.fires_at.0,
                c.due.0,
                text
            ],
        )
    })?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Links

pub(super) struct Link {
    pub item: String,
    pub situation: Option<String>,
    pub event: Option<String>,
    pub ended_event: Option<String>,
}

pub(super) fn link(db: &Db, key: &str) -> Result<Option<Link>> {
    Ok(db.read_sql(|c| {
        c.query_row(
            "SELECT item, situation, event, ended_event FROM delivery_links WHERE key = ?1",
            [key],
            |r| {
                Ok(Link {
                    item: r.get(0)?,
                    situation: r.get(1)?,
                    event: r.get(2)?,
                    ended_event: r.get(3)?,
                })
            },
        )
        .optional()
    })?)
}

pub(super) fn links(db: &Db, prefix: &str) -> Result<Vec<(String, Link)>> {
    Ok(db.read_sql(|c| {
        let mut q = c.prepare(
            "SELECT key, item, situation, event, ended_event FROM delivery_links
             WHERE substr(key, 1, length(?1)) = ?1 ORDER BY at, key",
        )?;
        q.query_map([prefix], |r| {
            Ok((
                r.get(0)?,
                Link {
                    item: r.get(1)?,
                    situation: r.get(2)?,
                    event: r.get(3)?,
                    ended_event: r.get(4)?,
                },
            ))
        })?
        .collect()
    })?)
}

pub(super) fn put_link(db: &Db, key: &str, l: &Link, at: Time) -> Result<()> {
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO delivery_links (key, item, situation, event, ended_event, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (key) DO UPDATE SET situation = ?3, event = ?4, ended_event = ?5",
            params![key, l.item, l.situation, l.event, l.ended_event, at.0],
        )
    })?;
    Ok(())
}
