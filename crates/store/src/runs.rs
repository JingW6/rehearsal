//! Runs: one seeded play-through of a choice under a frame (design §04, "Run"). A run
//! reads every observed record dated before its as-of time and stored by its cut, so a
//! run whose history held erased content can no longer be replayed and says so.

use kernel::api::StoreError;
use kernel::engine::Frame;
use kernel::nouns::{Choice, EntityId, Time};
use rusqlite::params;

use crate::{Db, Sql};

/// A run as the store keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct RunRecord {
    pub seq: i64,
    pub frame: Frame,
    pub run: u64,
    /// The entity the choice was about; `None` once erased.
    pub subject: Option<EntityId>,
    /// The choice played; `None` once erased.
    pub choice: Option<Choice>,
    /// False once content the run read has been erased.
    pub replayable: bool,
    pub recorded_at: Time,
}

impl Db {
    /// Record that run `run` of a frame played a choice. Returns its `seq`.
    pub fn record_run(
        &self,
        frame: &Frame,
        choice: &Choice,
        run: u64,
        at: Time,
    ) -> Result<i64, StoreError> {
        let frame_json = serde_json::to_string(frame).sql()?;
        let choice_json = serde_json::to_string(choice).sql()?;
        self.tx(|tx| {
            tx.execute(
                "INSERT INTO runs (frame, run, as_of, cut, subject, choice, recorded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    frame_json,
                    run as i64,
                    frame.as_of.0,
                    frame.recorded_at.0,
                    choice.subject.as_str(),
                    choice_json,
                    at.0
                ],
            )
            .sql()?;
            Ok(tx.last_insert_rowid())
        })
    }

    /// Every run recorded, in order.
    pub fn runs(&self) -> Result<Vec<RunRecord>, StoreError> {
        type Found = (i64, String, i64, Option<String>, Option<String>, bool, i64);
        let found: Vec<Found> = self.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT seq, frame, run, subject, choice, replayable, recorded_at
                     FROM runs ORDER BY seq",
            )?;
            let rows = q.query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?;
            rows.collect()
        })?;
        found
            .into_iter()
            .map(
                |(seq, frame, run, subject, choice, replayable, recorded_at)| {
                    Ok(RunRecord {
                        seq,
                        frame: serde_json::from_str(&frame).sql()?,
                        run: run as u64,
                        subject: subject.map(EntityId::new),
                        choice: choice.map(|c| serde_json::from_str(&c)).transpose().sql()?,
                        replayable,
                        recorded_at: Time(recorded_at),
                    })
                },
            )
            .collect()
    }
}
