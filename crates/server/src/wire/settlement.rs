//! Reuse the last successful settlement within a sync. A change that could
//! affect even one observer still runs the whole loop, in kernel order.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Included};

use kernel::api::{Appended, Cursor, Cut, LogId, Row, Rows, Store, StoreError};
use kernel::nouns::{EntityId, Event, EventType, SourceId, Time};
use scoring::observe::{Handles, MESSAGE, sent_by};
use store::Db;

use super::{Loop, has_forecasts};

/// Compare log positions even within the same recorded second. Erasure is the
/// one in-place change: a connection-local counter catches it on the server's
/// connection, and SQLite's data_version changes for other connections.
#[derive(Clone, Copy, PartialEq)]
struct Heads {
    observed: i64,
    cursors: i64,
    ledger: i64,
    erasures: i64,
    data_version: i64,
}

impl Heads {
    fn read(db: &Db, first: bool) -> Result<Self, String> {
        db.read_sql(|c| {
            if first {
                c.execute_batch(
                    "CREATE TEMP TABLE IF NOT EXISTS settlement_changes AS SELECT 0 AS erasures;
                     CREATE TEMP TRIGGER IF NOT EXISTS settlement_observed AFTER UPDATE ON main.observed
                     BEGIN UPDATE settlement_changes SET erasures = erasures + 1; END;
                     CREATE TEMP TRIGGER IF NOT EXISTS settlement_forecasts AFTER UPDATE ON main.forecasts
                     BEGIN UPDATE settlement_changes SET erasures = erasures + 1; END;",
                )?;
            }
            c.query_row(
                "SELECT coalesce((SELECT max(seq) FROM observed), 0),
                        coalesce((SELECT max(seq) FROM cursors), 0),
                        (SELECT max(s) FROM (SELECT max(seq) s FROM forecasts
                         UNION ALL SELECT max(seq) FROM resolutions
                         UNION ALL SELECT max(seq) FROM corrections
                         UNION ALL SELECT max(seq) FROM scores)),
                        erasures, data_version FROM temp.settlement_changes, pragma_data_version",
                [],
                |row| Ok(Self {
                    observed: row.get(0)?,
                    cursors: row.get(1)?,
                    ledger: row.get(2)?,
                    erasures: row.get(3)?,
                    data_version: row.get(4)?,
                }),
            )
        })
        .map_err(|e| e.0)
    }
}

/// Keep only dependencies, never observed contents. Include closed questions:
/// both silence and a void may be corrected by a later arrival.
#[derive(Default)]
struct Watch {
    subjects: BTreeSet<EntityId>,
    voids: BTreeSet<EventType>,
    dues: BTreeSet<Time>,
    marks: BTreeMap<SourceId, Time>,
}

impl Watch {
    fn affected(&self, e: &Event, handles: &Handles) -> bool {
        // Edits and deletes can remove a relevant record regardless of the
        // replacement's sender. Predicates read events naming their subject,
        // replies also read the sender, and void conditions can name a recipient.
        e.supersedes.is_some()
            || e.deleted
            || e.erased
            || self.voids.contains(&e.kind)
            || e.entities.iter().any(|id| self.subjects.contains(id))
            || (e.kind.as_str() == MESSAGE
                && sent_by(e, handles).is_some_and(|id| self.subjects.contains(id)))
    }

    fn crossed_due(&self, cursor: &Cursor) -> bool {
        // A new source can change the minimum even for an empty carrier list.
        let Some(&old) = self.marks.get(&cursor.source) else {
            return true;
        };
        let new = cursor.watermark;
        self.dues
            .range((Excluded(old.min(new)), Included(old.max(new))))
            .next()
            .is_some()
    }
}

/// Collect the inputs of the existing replay without another read of either log.
struct Replay<'a> {
    db: &'a Db,
    watch: RefCell<Watch>,
}

impl Store for Replay<'_> {
    fn read(&self, log: LogId, cut: &Cut) -> Result<Rows, StoreError> {
        let rows = self.db.read(log, cut)?;
        let mut watch = self.watch.borrow_mut();
        if log == LogId::Observed {
            watch.marks.clone_from(&rows.watermarks);
        }
        if log == LogId::Ledger && watch.subjects.is_empty() {
            for row in &rows.rows {
                if let Row::Forecast(f) = row {
                    let q = &f.question;
                    watch.subjects.insert(q.subject.clone());
                    watch.dues.insert(q.due);
                    watch
                        .voids
                        .extend(q.void_if.iter().map(|v| v.event.clone()));
                }
            }
        }
        Ok(rows)
    }

    fn append(
        &self,
        log: LogId,
        at: Time,
        rows: &[Row],
        cursor: Option<&Cursor>,
    ) -> Result<Appended, StoreError> {
        self.db.append(log, at, rows, cursor)
    }
}

pub(super) struct Checkpoint {
    now: Time,
    heads: Heads,
    watch: Watch,
    handles: Handles,
}

impl Checkpoint {
    fn advance(&mut self, now: Time, heads: Heads, rows: &[Row], cursor: Option<&Cursor>) -> bool {
        let expected = Heads {
            observed: self.heads.observed + rows.len() as i64,
            cursors: self.heads.cursors + i64::from(cursor.is_some()),
            ..self.heads
        };
        if self.now != now || heads != expected || cursor.is_some_and(|c| self.watch.crossed_due(c))
        {
            return false;
        }
        for row in rows {
            let Row::Event(e) = row else { return false };
            if self.watch.affected(e, &self.handles) {
                return false;
            }
        }
        self.heads = heads;
        if let Some(c) = cursor {
            self.watch.marks.insert(c.source.clone(), c.watermark);
        }
        true
    }

    /// Settle, reusing the last settlement if nothing it depends on changed. Returns
    /// whether a new resolution or correction was written: only those move a cited
    /// belief (issue #56).
    pub(super) fn settle_after(
        last: &mut Option<Self>,
        found: &Loop,
        db: &Db,
        now: Time,
        rows: &[Row],
        cursor: Option<&Cursor>,
    ) -> Result<bool, String> {
        if last.is_none() && !has_forecasts(db)? {
            return Ok(false);
        }
        let mut heads = Heads::read(db, last.is_none())?;
        if let Some(previous) = last
            && previous.advance(now, heads, rows, cursor)
        {
            return Ok(false);
        }
        *last = None;
        let replay = Replay {
            db,
            watch: RefCell::default(),
        };
        let scoring = found.scoring();
        let done = scoring.settle(&replay, now).map_err(|e| e.to_string())?;
        // Account for our writes only. Reading the positions again here could
        // accidentally include a concurrent append that replay did not see.
        heads.ledger += (done.resolved + done.voided + done.corrected + done.scored) as i64;
        *last = Some(Self {
            now,
            heads,
            watch: replay.watch.into_inner(),
            handles: scoring.handles().clone(),
        });
        Ok(done.resolved + done.corrected > 0)
    }
}
