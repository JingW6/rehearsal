//! The pack install record (design §04 "Pack install", §08; issue 63, with #36): which
//! packs in `packs/` are archived. An archived pack stays loaded, so its entities are
//! read and its open forecasts settle, and nothing new opens from it.

use std::collections::BTreeSet;

use kernel::api::StoreError;
use kernel::nouns::Time;
use rusqlite::params;

use crate::{Db, Sql};

impl Db {
    /// Archive a pack, by its name, which is not empty. Archiving it again keeps the
    /// first time.
    pub fn archive_pack(&self, pack: &str, at: Time) -> Result<(), StoreError> {
        self.tx(|tx| {
            tx.execute(
                "INSERT INTO pack_installs (pack, archived_at) VALUES (?1, ?2)
                 ON CONFLICT (pack) DO UPDATE SET archived_at = excluded.archived_at
                 WHERE archived_at IS NULL",
                params![pack, at.0],
            )
            .sql()?;
            Ok(())
        })
    }

    /// The packs archived, by name.
    pub fn archived_packs(&self) -> Result<BTreeSet<String>, StoreError> {
        self.read_sql(|c| {
            let mut q =
                c.prepare("SELECT pack FROM pack_installs WHERE archived_at IS NOT NULL")?;
            let rows = q.query_map([], |r| r.get(0))?;
            rows.collect()
        })
    }
}
