//! The erasure operation (design §08 "Erasure", `spec/tla/Erase.tla`): content is removed
//! from every copy, each row stays with a content-free marker, and runs that used the
//! content are marked not replayable. Guarantee 1 reads "append-only, except erasure".
//!
//! "Forget this person" erases an entity: every event that names them in the three logs
//! (and every version of those records), the forecasts about them with their
//! resolutions, corrections and scores, the beliefs about them, their registration and
//! their row in their kind's table, the relations at either end, the runs and jobs about
//! them. Ids, times and numbers
//! stay, so the ledger still adds up. Their text goes from the full-text index and their
//! embeddings from the vector table; blobs that only their records held are deleted; and
//! every snapshot is rewritten the same way.
//!
//! Deleted content is overwritten with zeros (`secure_delete`), and the full-text index is
//! merged afterwards, so no free page or old index segment keeps the text.
//!
//! The command that asks for this, and the keys, are package 6.3's.

use std::collections::BTreeSet;
use std::path::Path;

use kernel::api::StoreError;
use kernel::nouns::EntityId;
use rusqlite::{Connection, OpenFlags, Transaction, params};

use crate::logs::EVENT_TABLES;
use crate::project::refresh_entities;
use crate::{Db, Sql, configure, copies, migrate, refuse};

/// What to erase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// "Forget this person": everything about one entity.
    Entity(EntityId),
}

/// What an erasure did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Erased {
    /// Event rows emptied, in the three logs.
    pub records: usize,
    /// Forecasts, resolutions, corrections and scores marked.
    pub ledger: usize,
    pub beliefs: usize,
    /// Runs marked not replayable.
    pub runs: usize,
    /// Blob files deleted.
    pub blobs: usize,
    /// Snapshots rewritten.
    pub snapshots: usize,
}

/// A rule as first worded (design §08, `Erase.tla`), one switch per flaw. For the
/// property tests only: with one on, the operation does what that wording did.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// Forgetting leaves the rows as they were.
    AppendOnly,
    /// Forgetting deletes the rows.
    DeleteRows,
    /// Forgetting leaves the copies: snapshots, blobs, the index and the vectors.
    CopiesRemain,
    /// Runs that read the content stay marked replayable.
    RunsStayReplayable,
}

/// Which wording the operation follows. All off is the corrected rule.
#[derive(Clone, Copy, Debug, Default)]
struct Wording {
    append_only: bool,
    delete_rows: bool,
    copies_remain: bool,
    runs_stay_replayable: bool,
}

impl Db {
    /// Erase everything about the target, from the database, its blobs and every
    /// snapshot. Snapshots are rewritten first, so an erasure that stops part way can be
    /// asked for again and finish.
    pub fn erase(&self, target: &Target) -> Result<Erased, StoreError> {
        self.erase_with(target, Wording::default())
    }

    /// Erase as a first wording did. For the property tests only.
    #[cfg(feature = "first-wording")]
    pub fn erase_as_first_worded(
        &self,
        target: &Target,
        flaws: &[FirstWording],
    ) -> Result<Erased, StoreError> {
        self.erase_with(
            target,
            Wording {
                append_only: flaws.contains(&FirstWording::AppendOnly),
                delete_rows: flaws.contains(&FirstWording::DeleteRows),
                copies_remain: flaws.contains(&FirstWording::CopiesRemain),
                runs_stay_replayable: flaws.contains(&FirstWording::RunsStayReplayable),
            },
        )
    }

    fn erase_with(&self, target: &Target, w: Wording) -> Result<Erased, StoreError> {
        let mut done = Erased::default();
        if !w.copies_remain {
            for snapshot in self.snapshots()? {
                if erase_file(&snapshot, target, w)? {
                    done.snapshots += 1;
                }
            }
        }
        let (erased, blobs) = self.tx(|tx| erase_rows(tx, target, w))?;
        for hash in &blobs {
            copies::remove_blob(self, hash)?;
        }
        Ok(Erased {
            blobs: blobs.len(),
            snapshots: done.snapshots,
            ..erased
        })
    }
}

/// Erase in a snapshot file. True when it held anything to erase.
fn erase_file(path: &Path, target: &Target, w: Wording) -> Result<bool, StoreError> {
    let mut conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .sql()?;
    if migrate::version(&conn).sql()? > migrate::SCHEMA_VERSION {
        return refuse(format!("{} was written by a newer version", path.display()));
    }
    configure(&conn).sql()?;
    migrate::up(&mut conn).sql()?;
    let tx = conn.transaction().sql()?;
    let (erased, _) = erase_rows(&tx, target, w)?;
    tx.commit().sql()?;
    Ok(erased != Erased::default())
}

/// Seqs as a JSON array, for `IN (SELECT value FROM json_each(?))`.
fn list(seqs: &BTreeSet<i64>) -> String {
    serde_json::to_string(seqs).expect("numbers serialize")
}

fn seqs(tx: &Transaction, sql: &str, param: &str) -> Result<BTreeSet<i64>, StoreError> {
    let mut q = tx.prepare(sql).sql()?;
    let found = q.query_map([param], |r| r.get(0)).sql()?;
    found.collect::<Result<_, _>>().sql()
}

const IN: &str = "IN (SELECT value FROM json_each(?1))";

/// Erase in one database, inside its transaction. Returns what it did and the blobs no
/// remaining record holds, whose files go once the transaction commits.
fn erase_rows(
    tx: &Transaction,
    target: &Target,
    w: Wording,
) -> Result<(Erased, Vec<String>), StoreError> {
    let Target::Entity(who) = target;
    let who = who.as_str();
    let mut done = Erased::default();

    // Event rows that name them, in each log.
    let naming = |table: &str| {
        seqs(
            tx,
            &format!(
                "SELECT seq FROM {table} WHERE erased = 0
                 AND EXISTS (SELECT 1 FROM json_each({table}.entities) WHERE value = ?1)"
            ),
            who,
        )
    };
    let mut events: Vec<(&str, BTreeSet<i64>)> = Vec::new();
    for table in EVENT_TABLES {
        events.push((table, naming(table)?));
    }
    // Every version of an observed record goes with it.
    let observed = &mut events[0].1;
    loop {
        let more = seqs(
            tx,
            &format!(
                "SELECT seq FROM observed WHERE erased = 0 AND seq NOT {IN} AND (
                   supersedes IN (SELECT id FROM observed WHERE seq {IN})
                   OR id IN (SELECT supersedes FROM observed WHERE seq {IN}))"
            ),
            &list(observed),
        )?;
        if more.is_empty() {
            break;
        }
        observed.extend(more);
    }
    let observed = events[0].1.clone();
    let records = list(&observed);

    // Others named on the same records: their state is read again without them.
    let mut others: BTreeSet<String> = BTreeSet::new();
    {
        let mut q = tx
            .prepare(&format!(
                "SELECT j.value FROM observed o, json_each(o.entities) j WHERE o.seq {IN}"
            ))
            .sql()?;
        let found = q.query_map([&records], |r| r.get::<_, String>(0)).sql()?;
        for id in found {
            others.insert(id.sql()?);
        }
        others.remove(who);
    }

    let forecasts = seqs(
        tx,
        "SELECT seq FROM forecasts WHERE erased = 0 AND subject = ?1",
        who,
    )?;
    let forecast_list = list(&forecasts);
    let about: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM beliefs WHERE about = ?1)
                 OR EXISTS (SELECT 1 FROM runs WHERE subject = ?1)
                 OR EXISTS (SELECT 1 FROM jobs WHERE subject = ?1)
                 OR EXISTS (SELECT 1 FROM entities WHERE id = ?1)
                 OR EXISTS (SELECT 1 FROM relations WHERE from_entity = ?1 OR to_entity = ?1)",
            [who],
            |r| r.get(0),
        )
        .sql()?;
    if events.iter().all(|(_, s)| s.is_empty()) && forecasts.is_empty() && !about {
        return Ok((done, Vec::new()));
    }
    let of_forecasts = format!("forecast IN (SELECT id FROM forecasts WHERE seq {IN})");

    // Blobs only these records held.
    let blobs: Vec<String> = {
        let mut q = tx
            .prepare(&format!(
                "SELECT DISTINCT a.blob FROM attachments a WHERE a.record {IN}
                 AND NOT EXISTS (SELECT 1 FROM attachments b JOIN observed o ON o.seq = b.record
                                 WHERE b.blob = a.blob AND o.erased = 0 AND o.seq NOT {IN})"
            ))
            .sql()?;
        let found = q.query_map([&records], |r| r.get(0)).sql()?;
        found.collect::<Result<_, _>>().sql()?
    };

    // Runs about them, and runs whose history held the records.
    if !w.runs_stay_replayable {
        done.runs = tx
            .execute(
                &format!(
                    "UPDATE runs SET replayable = 0 WHERE replayable = 1 AND (subject = ?2
                     OR EXISTS (SELECT 1 FROM observed o WHERE o.seq {IN}
                                AND o.at < runs.as_of AND o.recorded_at <= runs.cut))"
                ),
                params![records, who],
            )
            .sql()?;
    }

    done.records = events.iter().map(|(_, s)| s.len()).sum();
    if w.append_only {
        // As first worded: the rows stay as they were.
    } else if w.delete_rows {
        done.ledger = delete_rows(tx, &events, &forecast_list, &of_forecasts, who)?;
    } else {
        for (table, set) in &events {
            tx.execute(
                &format!(
                    "UPDATE {table} SET entities = '[]', fields = '{{}}', content_key = NULL,
                     erased = 1 WHERE seq {IN}"
                ),
                [list(set)],
            )
            .sql()?;
        }
        done.ledger = erase_ledger(tx, &forecast_list)?;
        done.beliefs = tx
            .execute(
                "UPDATE beliefs SET about = NULL, erased = 1, estimate = CASE
                   WHEN json_type(estimate) = 'text' THEN '\"\"' ELSE estimate END
                 WHERE about = ?1",
                [who],
            )
            .sql()?;
        tx.execute(
            "UPDATE runs SET subject = NULL, choice = NULL WHERE subject = ?1",
            [who],
        )
        .sql()?;
        tx.execute(
            "UPDATE jobs SET subject = NULL, input = NULL WHERE subject = ?1",
            [who],
        )
        .sql()?;
        let registered = seqs(tx, "SELECT seq FROM entities WHERE id = ?1", who)?;
        tx.execute(
            "UPDATE entities SET id = NULL, keys = '{}', stated = '{}', erased = 1 WHERE id = ?1",
            [who],
        )
        .sql()?;
        for seq in registered {
            crate::project::refresh_registration(tx, seq)?;
        }
        // Relations at either end: their id goes, the row stays, marked.
        tx.execute(
            "UPDATE relations SET erased = 1,
               from_entity = CASE WHEN from_entity = ?1 THEN NULL ELSE from_entity END,
               to_entity = CASE WHEN to_entity = ?1 THEN NULL ELSE to_entity END
             WHERE from_entity = ?1 OR to_entity = ?1",
            [who],
        )
        .sql()?;
    }

    // The copies inside the database: the index and the vectors.
    if !w.copies_remain && !w.delete_rows {
        tx.execute(
            &format!("UPDATE search SET text = '' WHERE rowid {IN}"),
            [&records],
        )
        .sql()?;
        tx.execute(
            &format!("UPDATE vectors SET embedding = NULL WHERE record {IN}"),
            [&records],
        )
        .sql()?;
    }
    if !w.copies_remain {
        // Merge the index, so no old segment keeps a term.
        tx.execute("INSERT INTO search (search) VALUES ('optimize')", [])
            .sql()?;
        let marked = list_text(&blobs);
        tx.execute(
            &format!("UPDATE blobs SET erased = 1 WHERE hash {IN}"),
            [marked],
        )
        .sql()?;
    }
    refresh_entities(tx, &others)?;
    let blobs = if w.copies_remain { Vec::new() } else { blobs };
    Ok((done, blobs))
}

/// Redact ledger text and mark scores while retaining numeric history.
pub(crate) fn erase_ledger(tx: &Transaction, forecast_list: &str) -> Result<usize, StoreError> {
    let of_forecasts = format!("forecast IN (SELECT id FROM forecasts WHERE seq {IN})");
    let mut count = 0;
    for table in ["resolutions", "corrections"] {
        count += tx
            .execute(
                &format!(
                    "UPDATE {table} SET erased = 1, found = CASE
                           WHEN json_type(found, '$.value') = 'text' THEN '{{\"value\":\"\"}}'
                           ELSE found END
                         WHERE erased = 0 AND {of_forecasts}"
                ),
                [forecast_list],
            )
            .sql()?;
    }
    count += tx
        .execute(
            &format!("UPDATE scores SET erased = 1 WHERE erased = 0 AND {of_forecasts}"),
            [forecast_list],
        )
        .sql()?;
    count += tx
        .execute(
            &format!("UPDATE forecasts SET subject = NULL, erased = 1 WHERE seq {IN}"),
            [forecast_list],
        )
        .sql()?;
    Ok(count)
}

fn list_text(items: &[String]) -> String {
    serde_json::to_string(items).expect("strings serialize")
}

/// As first worded: a plain delete. The database refuses deletes on log rows, so this
/// wording has to lift that guard for the length of its transaction.
fn delete_rows(
    tx: &Transaction,
    events: &[(&str, BTreeSet<i64>)],
    forecast_list: &str,
    of_forecasts: &str,
    who: &str,
) -> Result<usize, StoreError> {
    let guards: Vec<(String, String)> = {
        let mut q = tx
            .prepare("SELECT name, sql FROM sqlite_schema WHERE type = 'trigger' AND name LIKE '%_never_deleted'")
            .sql()?;
        let found = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).sql()?;
        found.collect::<Result<_, _>>().sql()?
    };
    for (name, _) in &guards {
        tx.execute_batch(&format!("DROP TRIGGER \"{name}\""))
            .sql()?;
    }
    let records = list(&events[0].1);
    for sql in [
        format!("DELETE FROM attachments WHERE record {IN}"),
        format!("DELETE FROM vectors WHERE record {IN}"),
        format!("DELETE FROM search WHERE rowid {IN}"),
    ] {
        tx.execute(&sql, [&records]).sql()?;
    }
    for (table, set) in events {
        tx.execute(&format!("DELETE FROM {table} WHERE seq {IN}"), [list(set)])
            .sql()?;
    }
    let mut ledger = 0;
    for table in ["scores", "resolutions", "corrections"] {
        ledger += tx
            .execute(
                &format!("DELETE FROM {table} WHERE {of_forecasts}"),
                [forecast_list],
            )
            .sql()?;
    }
    ledger += tx
        .execute(
            &format!("DELETE FROM forecasts WHERE seq {IN}"),
            [forecast_list],
        )
        .sql()?;
    tx.execute("DELETE FROM beliefs WHERE about = ?1", [who])
        .sql()?;
    for (_, sql) in &guards {
        tx.execute_batch(sql).sql()?;
    }
    Ok(ledger)
}
