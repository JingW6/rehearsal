//! Extraction scored per source (Builds 4 and 10). Your confirmations and dismissals are
//! the labels. The first 50 items from a source all go to "maybe"; after that its items
//! show as open once 8 in 10 of your answers on it are confirmations.

use serde::Serialize;
use store::rusqlite::{self, Connection};

use crate::{ANSWERS, CONFIRMED_SHARE, Commitments, FIRST, Result};

/// How extraction has done on one source.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SourceScore {
    pub source: String,
    /// Items found in it.
    pub items: u64,
    /// Items you confirmed or dismissed.
    pub answered: u64,
    pub confirmed: u64,
    pub dismissed: u64,
    /// The Brier score of extraction's confidence against your answers: the mean of
    /// (confidence − 1)² over confirmed items and confidence² over dismissed ones. Lower
    /// is better. None until you answer one.
    pub brier: Option<f64>,
    /// Its new items can show as open, not only as "maybe".
    pub shows_open: bool,
}

fn counts(c: &Connection, source: &str) -> rusqlite::Result<(u64, u64, u64, Option<f64>)> {
    c.query_row(
        "SELECT count(*),
                count(*) FILTER (WHERE answered = 'confirmed'),
                count(*) FILTER (WHERE answered = 'dismissed'),
                avg(CASE answered
                        WHEN 'confirmed' THEN (confidence - 1.0) * (confidence - 1.0)
                        WHEN 'dismissed' THEN confidence * confidence
                    END)
         FROM commitments_items WHERE source = ?1",
        [source],
        |r| {
            let n = |i: usize| r.get::<_, i64>(i).map(|v| v.max(0) as u64);
            Ok((n(0)?, n(1)?, n(2)?, r.get(3)?))
        },
    )
}

fn earned(items: u64, confirmed: u64, dismissed: u64) -> bool {
    let answered = confirmed + dismissed;
    items >= FIRST
        && answered >= ANSWERS
        && confirmed as f64 >= CONFIRMED_SHARE * answered as f64 - 1e-9
}

/// Whether a new item from this source can show as open.
pub(crate) fn shows_open(c: &Connection, source: &str) -> rusqlite::Result<bool> {
    let (items, confirmed, dismissed, _) = counts(c, source)?;
    Ok(earned(items, confirmed, dismissed))
}

pub(crate) fn score(c: &Connection, source: &str) -> rusqlite::Result<SourceScore> {
    let (items, confirmed, dismissed, brier) = counts(c, source)?;
    Ok(SourceScore {
        source: source.to_owned(),
        items,
        answered: confirmed + dismissed,
        confirmed,
        dismissed,
        brier,
        shows_open: earned(items, confirmed, dismissed),
    })
}

impl Commitments<'_> {
    /// Extraction's score on each source it has found items in.
    pub fn sources(&self) -> Result<Vec<SourceScore>> {
        Ok(self.db.read_sql(|c| {
            let mut q =
                c.prepare("SELECT DISTINCT source FROM commitments_items ORDER BY source")?;
            let names: Vec<String> = q
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            names.iter().map(|s| score(c, s)).collect()
        })?)
    }
}
