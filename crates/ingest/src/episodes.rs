//! Threading records into episodes (sentence 6; design §05 "Episode": a thread, meeting
//! or stretch of related records). Ingest groups; the summary and topics are memory's.
//!
//! - The messages of one thread at one source are one episode.
//! - A message with no thread is an episode of its own; so is each meeting.
//! - A later version, a tombstone and the records read from an attachment are in the
//!   episode of the record they follow.
//! - A gap marks where scope left a message of the thread out. It holds the time and a
//!   hash of the route, never the message.

use std::fmt;

use kernel::nouns::{Event, EventId, Time, Value};
use sha2::{Digest, Sha256};
use sources::files::envelope::hex;
use store::Db;
use store::rusqlite::{OptionalExtension, params};

use crate::{Line, Result, tables};

/// One episode: `thread/<hash>` or `meeting/<hash>`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EpisodeId(pub String);

impl EpisodeId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for EpisodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for EpisodeId {
    fn from(id: &str) -> Self {
        EpisodeId(id.to_owned())
    }
}

/// Where scope left a message of a thread out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub at: Time,
}

fn id(kind: &str, key: serde_json::Value) -> EpisodeId {
    EpisodeId(format!(
        "{kind}/{}",
        hex(&Sha256::digest(key.to_string().as_bytes()))
    ))
}

/// The thread a message belongs to at its source, if it names one.
pub(crate) fn thread_of(record: &Event, line: &Line) -> Option<EpisodeId> {
    if record.kind.as_str() != "message" {
        return None;
    }
    let thread = record.fields.get("thread_id").and_then(Value::as_text)?;
    if thread.is_empty() {
        return None;
    }
    Some(id(
        "thread",
        serde_json::json!(["thread", line.source, line.account_id, thread]),
    ))
}

/// The episode a new record starts in, and its kind.
pub(crate) fn assign(record: &Event, line: &Line) -> Option<(EpisodeId, &'static str)> {
    match record.kind.as_str() {
        "message" => Some((
            thread_of(record, line)
                .unwrap_or_else(|| id("thread", serde_json::json!(["record", record.id.as_str()]))),
            "thread",
        )),
        "event" => Some((
            id(
                "meeting",
                serde_json::json!(["meeting", record.id.as_str()]),
            ),
            "meeting",
        )),
        _ => None,
    }
}

pub(crate) fn kind_of(episode: &EpisodeId) -> &'static str {
    if episode.0.starts_with("meeting/") {
        "meeting"
    } else {
        "thread"
    }
}

/// The episodes of one data folder.
pub struct Episodes<'a> {
    db: &'a Db,
}

impl<'a> Episodes<'a> {
    pub fn open(db: &'a Db) -> Result<Episodes<'a>> {
        tables::make(db)?;
        Ok(Episodes { db })
    }

    /// The episode a stored record is in.
    pub fn of(&self, record: &EventId) -> Result<Option<EpisodeId>> {
        let ep: Option<String> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT e.episode FROM ingest_episodes e JOIN observed o ON o.id = e.record
                 WHERE e.record = ?1",
                [record.as_str()],
                |r| r.get(0),
            )
            .optional()
        })?;
        Ok(ep.map(EpisodeId))
    }

    /// The stored records of an episode, in source time order.
    pub fn records(&self, episode: &EpisodeId) -> Result<Vec<EventId>> {
        let ids: Vec<String> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT e.record FROM ingest_episodes e JOIN observed o ON o.id = e.record
                 WHERE e.episode = ?1 ORDER BY e.at, o.seq",
            )?;
            let rows = q.query_map(params![episode.as_str()], |r| r.get(0))?;
            rows.collect()
        })?;
        Ok(ids.into_iter().map(EventId::new).collect())
    }

    /// Where scope left messages of the episode out, in time order.
    pub fn gaps(&self, episode: &EpisodeId) -> Result<Vec<Gap>> {
        let at: Vec<i64> = self.db.read_sql(|c| {
            let mut q =
                c.prepare("SELECT at FROM ingest_gaps WHERE episode = ?1 ORDER BY at, item")?;
            let rows = q.query_map(params![episode.as_str()], |r| r.get(0))?;
            rows.collect()
        })?;
        Ok(at.into_iter().map(|t| Gap { at: Time(t) }).collect())
    }
}
