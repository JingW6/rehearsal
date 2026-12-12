//! Repair evidence in one copy of a store. File cleanup runs after all
//! snapshots and the live database commit. A stopped repair can be repeated.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kernel::api::StoreError;
use kernel::nouns::Value;
use rusqlite::{Transaction, params};

use crate::{Db, OpenError, Sql, erase, folder, project};

impl Db {
    /// Inspect without creating folders, migrating, or sweeping blobs. For
    /// repair, use the same checks and secure deletion as a normal open.
    pub fn for_retention(root: &Path, path: &Path, read_only: bool) -> Result<Self, OpenError> {
        let local = |p: &Path| {
            p.symlink_metadata()
                .map_err(|e| OpenError::Io(e.to_string()))
        };
        if path != root.join(folder::DB_FILE) {
            let dir = root.join(folder::SNAPSHOTS);
            if path.parent() != Some(dir.as_path()) || !local(&dir)?.is_dir() {
                return Err(OpenError::Io("expected a local snapshot".into()));
            }
        }
        let file = local(path)?;
        if !file.is_file() {
            return Err(OpenError::Io("expected a regular database file".into()));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if file.nlink() != 1 {
                return Err(OpenError::Io("refusing a linked database".into()));
            }
        }
        Self::checked(root, path, read_only)
    }

    /// Attachments have already been written and verified. Redirect surviving
    /// citations and tombstone rejected rows together with their derived data.
    pub fn retire_archives(
        &self,
        originals: &BTreeSet<String>,
        kept: &BTreeMap<String, String>,
        erased: &BTreeSet<String>,
        derived: impl FnOnce(&Transaction, &str, &str) -> rusqlite::Result<()>,
    ) -> Result<(), StoreError> {
        let hashes = serde_json::to_string(originals).sql()?;
        let removed = serde_json::to_string(erased).sql()?;
        let affected =
            serde_json::to_string(&kept.keys().chain(erased).collect::<Vec<_>>()).sql()?;
        self.tx(|tx| {
            let rows = crate::logs::read_events(
                tx,
                "observed",
                "id IN (SELECT value FROM json_each(?1)) AND erased = 0",
                [&affected],
            )?;
            let mut entities = BTreeSet::new();
            for (seq, mut event) in rows {
                entities.extend(event.entities.iter().map(ToString::to_string));
                if let Some(hash) = kept.get(event.id.as_str()) {
                    tx.execute(
                        "INSERT INTO record_evidence (record, hash) VALUES (?1, ?2)",
                        params![seq, hash],
                    ).sql()?;
                    event.fields.insert("raw_ref".into(), Value::Text(format!("blob://{hash}")));
                } else {
                    tx.execute(
                        "UPDATE observed SET erased = 1, entities = '[]', fields = '{}',
                         content_key = NULL WHERE seq = ?1",
                        [seq],
                    ).sql()?;
                    tx.execute("UPDATE vectors SET embedding = NULL WHERE record = ?1", [seq]).sql()?;
                    event.fields.clear();
                }
                tx.execute(
                    "UPDATE search SET text = ?1 WHERE rowid = ?2",
                    params![project::text_of(&event), seq],
                ).sql()?;
            }
            tx.execute("INSERT INTO search(search) VALUES ('optimize')", []).sql()?;
            tx.execute(
                "UPDATE runs SET replayable = 0 WHERE replayable = 1 AND EXISTS (
                    SELECT 1 FROM observed o WHERE o.id IN (SELECT value FROM json_each(?1))
                    AND o.at < runs.as_of AND o.recorded_at <= runs.cut)",
                [&affected],
            ).sql()?;
            let forecasts: Vec<i64> = tx.prepare(
                "WITH gone AS (SELECT value FROM json_each(?1))
                 SELECT seq FROM forecasts WHERE NOT erased AND (
                    json_extract(question, '$.stimulus') IN gone OR id IN (
                      SELECT forecast FROM resolutions, json_each(resolutions.cites) j WHERE j.value IN gone
                      UNION SELECT forecast FROM corrections, json_each(corrections.cites) j WHERE j.value IN gone))",
            ).sql()?.query_map([&removed], |r| r.get(0)).sql()?.collect::<Result<_, _>>().sql()?;
            erase::erase_ledger(tx, &serde_json::to_string(&forecasts).sql()?)?;
            derived(tx, &removed, &hashes).sql()?;
            tx.execute(
                "UPDATE blobs SET erased = 1 WHERE hash IN (SELECT value FROM json_each(?1))",
                [hashes],
            ).sql()?;
            project::refresh_entities(tx, &entities)
        })
    }
}
