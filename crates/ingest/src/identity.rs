//! Identity links (sentence 5; design §08 "Entity merge", §05 "Identity link"): a handle
//! (an address, a number, a name) linked to an entity. Links sit beside the records and
//! never inside them, so a merge changes no record and undoing it gives each entity its
//! records back. Every change is a new version of the handle's link; none is rewritten.
//!
//! A merge needs two different matching signals, and your yes: calling [`Identities::merge`]
//! is that yes.

use std::collections::BTreeSet;

use kernel::api::{Cut, LogId, Row, Store};
use kernel::nouns::{EntityId, EventId, Time};
use sha2::{Digest, Sha256};
use sources::files::envelope::hex;
use store::Db;
use store::rusqlite::{OptionalExtension, params};

use crate::{IngestError, Result, tables};

/// One merge, to undo by.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize)]
pub struct MergeId(pub String);

impl MergeId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One version of a handle's link.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct IdentityVersion {
    pub handle: String,
    pub version: u32,
    /// `None`: the handle is linked to no entity.
    pub entity: Option<EntityId>,
    /// What says the handle is this entity.
    pub signals: Vec<String>,
    /// The merge that made this version, if one did.
    pub merge: Option<MergeId>,
    pub recorded_at: Time,
}

/// A stored version: number, entity, signals, merge and when.
type VersionRow = (u32, Option<String>, String, Option<String>, i64);

/// The identity links of one data folder.
pub struct Identities<'a> {
    db: &'a Db,
}

fn signals_of(signals: &[&str]) -> Vec<String> {
    signals
        .iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

impl<'a> Identities<'a> {
    pub fn open(db: &'a Db) -> Result<Identities<'a>> {
        tables::make(db)?;
        Ok(Identities { db })
    }

    /// Link a handle to an entity: the handle's next version.
    pub fn link(
        &self,
        handle: &str,
        entity: &EntityId,
        signals: &[&str],
        now: Time,
    ) -> Result<u32> {
        let handle = privacy::handle(handle);
        if handle.is_empty() {
            return Err(IngestError::Invalid("a handle is not empty".into()));
        }
        let signals = signals_of(signals);
        let json = serde_json::to_string(&signals).expect("a list of text is JSON");
        Ok(self.db.write_sql(|tx| {
            let version: u32 = tx.query_row(
                "SELECT coalesce(max(version), 0) + 1 FROM ingest_identity WHERE handle = ?1",
                [&handle],
                |r| r.get(0),
            )?;
            tx.execute(
                "INSERT INTO ingest_identity (handle, version, entity, signals, merge, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, NULL, ?5)",
                params![handle, version, entity.as_str(), json, now.0],
            )?;
            Ok(version)
        })?)
    }

    /// The entity a handle is linked to now.
    pub fn entity_of(&self, handle: &str) -> Result<Option<EntityId>> {
        let handle = privacy::handle(handle);
        let entity: Option<Option<String>> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT entity FROM ingest_identity WHERE handle = ?1
                 ORDER BY version DESC LIMIT 1",
                [&handle],
                |r| r.get(0),
            )
            .optional()
        })?;
        Ok(entity.flatten().map(EntityId::new))
    }

    /// Every handle's link as it is now: the entity its latest version names, or none.
    pub fn links(&self) -> Result<Vec<(String, Option<EntityId>)>> {
        let rows: Vec<(String, Option<String>)> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT i.handle, i.entity FROM ingest_identity i
                 WHERE i.version = (SELECT max(version) FROM ingest_identity j
                                    WHERE j.handle = i.handle)
                 ORDER BY i.handle",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect()
        })?;
        Ok(rows
            .into_iter()
            .map(|(handle, entity)| (handle, entity.map(EntityId::new)))
            .collect())
    }

    /// Every version of a handle's link, oldest first.
    pub fn versions(&self, handle: &str) -> Result<Vec<IdentityVersion>> {
        let handle = privacy::handle(handle);
        let rows: Vec<VersionRow> = self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT version, entity, signals, merge, recorded_at FROM ingest_identity
                     WHERE handle = ?1 ORDER BY version",
            )?;
            let rows = q.query_map([&handle], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
            rows.collect()
        })?;
        Ok(rows
            .into_iter()
            .map(|(version, entity, signals, merge, at)| IdentityVersion {
                handle: handle.clone(),
                version,
                entity: entity.map(EntityId::new),
                signals: serde_json::from_str(&signals).unwrap_or_default(),
                merge: merge.map(MergeId),
                recorded_at: Time(at),
            })
            .collect())
    }

    /// The handles linked to an entity now.
    pub fn handles_of(&self, entity: &EntityId) -> Result<Vec<String>> {
        Ok(self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT i.handle FROM ingest_identity i
                 WHERE i.entity = ?1
                   AND i.version = (SELECT max(version) FROM ingest_identity j
                                    WHERE j.handle = i.handle)
                 ORDER BY i.handle",
            )?;
            let rows = q.query_map([entity.as_str()], |r| r.get(0))?;
            rows.collect()
        })?)
    }

    /// The current records of an entity: those whose author, recipients or attendees
    /// are its handles, or that name it.
    pub fn records_of(&self, entity: &EntityId) -> Result<Vec<EventId>> {
        let handles: BTreeSet<String> = self.handles_of(entity)?.into_iter().collect();
        let rows = self
            .db
            .read(
                LogId::Observed,
                &Cut {
                    recorded_at: Time::LATEST,
                },
            )?
            .rows;
        let events: Vec<_> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Event(e) => Some(e),
                _ => None,
            })
            .collect();
        let replaced: BTreeSet<&EventId> = events
            .iter()
            .filter_map(|e| e.supersedes.as_ref())
            .collect();
        let mut ids: Vec<EventId> = events
            .into_iter()
            .filter(|e| !e.deleted && !e.erased && !replaced.contains(&e.id))
            .filter(|e| {
                e.touches(entity)
                    || privacy::author(e).is_some_and(|a| handles.contains(&a))
                    || privacy::others(e).iter().any(|h| handles.contains(h))
            })
            .map(|e| e.id.clone())
            .collect();
        ids.sort();
        Ok(ids)
    }

    /// Merge `from` into `into`: every handle linked to `from` is linked to `into`, in a
    /// new version. It needs two different matching signals.
    pub fn merge(
        &self,
        from: &EntityId,
        into: &EntityId,
        signals: &[&str],
        now: Time,
    ) -> Result<MergeId> {
        let signals = signals_of(signals);
        let distinct: BTreeSet<String> = signals.iter().map(|s| s.to_lowercase()).collect();
        if distinct.len() < 2 {
            return Err(IngestError::Refused(
                "a merge needs two different matching signals".into(),
            ));
        }
        if from == into {
            return Err(IngestError::Refused(
                "an entity is not merged with itself".into(),
            ));
        }
        let handles = self.handles_of(from)?;
        if handles.is_empty() {
            return Err(IngestError::Refused(format!(
                "no handle is linked to {from}"
            )));
        }
        let key = serde_json::json!(["merge", from.as_str(), into.as_str(), now.0]).to_string();
        let id = MergeId(hex(&Sha256::digest(key.as_bytes())));
        let json = serde_json::to_string(&signals).expect("a list of text is JSON");
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO ingest_merges (id, from_entity, into_entity, signals, merged_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id.as_str(), from.as_str(), into.as_str(), json, now.0],
            )?;
            for handle in &handles {
                tx.execute(
                    "INSERT INTO ingest_identity (handle, version, entity, signals, merge, recorded_at)
                     SELECT ?1, max(version) + 1, ?2, ?3, ?4, ?5 FROM ingest_identity
                     WHERE handle = ?1",
                    params![handle, into.as_str(), json, id.as_str(), now.0],
                )?;
            }
            Ok(())
        })?;
        Ok(id)
    }

    /// Undo a merge: each handle it moved, and that has not been moved since, goes back
    /// to the entity it came from, in a new version.
    pub fn unmerge(&self, merge: &MergeId, now: Time) -> Result<()> {
        let found: Option<(String, Option<i64>)> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT from_entity, unmerged_at FROM ingest_merges WHERE id = ?1",
                [merge.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })?;
        let from = match found {
            None => {
                return Err(IngestError::Refused(format!(
                    "there is no merge {}",
                    merge.0
                )));
            }
            Some((_, Some(_))) => {
                return Err(IngestError::Refused(format!(
                    "merge {} was already undone",
                    merge.0
                )));
            }
            Some((from, None)) => from,
        };
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO ingest_identity (handle, version, entity, signals, merge, recorded_at)
                 SELECT i.handle, i.version + 1, ?2, '[]', NULL, ?3 FROM ingest_identity i
                 WHERE i.merge = ?1
                   AND i.version = (SELECT max(version) FROM ingest_identity j
                                    WHERE j.handle = i.handle)",
                params![merge.as_str(), from, now.0],
            )?;
            tx.execute(
                "UPDATE ingest_merges SET unmerged_at = ?2 WHERE id = ?1",
                params![merge.as_str(), now.0],
            )?;
            Ok(())
        })?;
        Ok(())
    }
}
