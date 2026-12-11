//! The job table (design §08 "Simulation job", `[Job]`): run sets, one run per seed.
//!
//! ```text
//! queued ──start──▶ running ──finish──▶ done
//!                     │ └────fail, first time──▶ queued (the same seed, tried again)
//!                     ├──────fail, second time─▶ failed, shown
//!                     └──the server stops──▶ running, held by no one
//!                                             └──resume, at the next start──▶ queued
//! ```
//!
//! A run is held by the worker that started it, through a [`Lease`]. A lease is not kept
//! across a restart, so a run left `running` by a server that died can be finished by no
//! one until [`JobTable::resume`] puts it back in the queue. A try cut short by a crash is
//! not counted against the seed: a crash is not a failure.
//!
//! The report counts every seed asked for: each is done, and in the shares, or failed,
//! and shown as failed. None is left out.

use kernel::api::StoreError;
use kernel::nouns::Time;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use store::{Db, rusqlite};

/// Tries per seed: a failed run is retried once on the same seed (section 08, "Failed
/// model call").
pub const TRIES_PER_SEED: u32 = 2;

pub type Seed = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SeedState {
    Queued,
    Running,
    Done,
    Failed,
}

impl SeedState {
    fn as_str(self) -> &'static str {
        match self {
            SeedState::Queued => "queued",
            SeedState::Running => "running",
            SeedState::Done => "done",
            SeedState::Failed => "failed",
        }
    }

    fn parse(text: &str) -> rusqlite::Result<SeedState> {
        Ok(match text {
            "queued" => SeedState::Queued,
            "running" => SeedState::Running,
            "done" => SeedState::Done,
            "failed" => SeedState::Failed,
            other => {
                return Err(rusqlite::Error::InvalidColumnType(
                    0,
                    format!("seed state {other}"),
                    rusqlite::types::Type::Text,
                ));
            }
        })
    }
}

/// One seed of a job, as stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeedRow {
    pub seed: Seed,
    pub state: SeedState,
    /// Tries counted against the seed: started and failed, finished, or running now.
    pub tries: u32,
}

/// A run held by the worker that started it. Finish it or fail it; it cannot be copied.
#[derive(Debug, PartialEq, Eq)]
pub struct Lease {
    job: String,
    seed: Seed,
}

impl Lease {
    pub fn job(&self) -> &str {
        &self.job
    }

    pub fn seed(&self) -> Seed {
        self.seed
    }
}

/// What a finished job reports: every seed asked for, each done or failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub asked: u32,
    /// The seeds the shares are built from.
    pub done: Vec<Seed>,
    /// The seeds shown as failed.
    pub failed: Vec<Seed>,
}

/// A job that is not done, for `status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedJob {
    pub id: String,
    pub state: String,
    pub subject: Option<String>,
    pub queued: u32,
    pub running: u32,
    pub done: u32,
    pub failed: u32,
}

/// A rule as first worded, for the property tests of `[Job]`. Never on in the app.
#[cfg(feature = "first-wording")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstWording {
    /// A failed run is left out of the shares: its seed is dropped.
    DropFailed,
    /// A restart leaves runs that were in flight where they were.
    NoResume,
}

/// The job table in one data folder.
pub struct JobTable<'a> {
    db: &'a Db,
    drop_failed: bool,
    resume: bool,
}

impl<'a> JobTable<'a> {
    pub fn new(db: &'a Db) -> JobTable<'a> {
        JobTable {
            db,
            drop_failed: false,
            resume: true,
        }
    }

    /// The table with the rules as first worded, one switch per flaw.
    #[cfg(feature = "first-wording")]
    pub fn as_first_worded(db: &'a Db, flaws: &[FirstWording]) -> JobTable<'a> {
        JobTable {
            db,
            drop_failed: flaws.contains(&FirstWording::DropFailed),
            resume: !flaws.contains(&FirstWording::NoResume),
        }
    }

    /// A new run set with `seeds` seeds, all queued. An id is used once.
    pub fn create(
        &self,
        id: &str,
        seeds: u32,
        subject: Option<&str>,
        input: Option<&serde_json::Value>,
        now: Time,
    ) -> Result<(), StoreError> {
        if seeds == 0 {
            return Err(StoreError(format!("job {id} asks for no seeds")));
        }
        let input = input.map(serde_json::Value::to_string);
        self.db.write_sql(|tx| {
            tx.execute(
                "INSERT INTO jobs (id, kind, state, subject, input, created_at)
                 VALUES (?1, 'run_set', 'queued', ?2, ?3, ?4)",
                params![id, subject, input, now.0],
            )?;
            let mut insert = tx.prepare(
                "INSERT INTO job_seeds (job, seed, state, tries) VALUES (?1, ?2, 'queued', 0)",
            )?;
            for seed in 0..seeds {
                insert.execute(params![id, seed])?;
            }
            Ok(())
        })
    }

    /// Take seed `seed` of `job` if it is queued: it runs, and the try is counted.
    pub fn start(&self, job: &str, seed: Seed) -> Result<Option<Lease>, StoreError> {
        self.db.write_sql(|tx| {
            let taken = tx.execute(
                "UPDATE job_seeds SET state = 'running', tries = tries + 1
                 WHERE job = ?1 AND seed = ?2 AND state = 'queued'",
                params![job, seed],
            )?;
            if taken == 0 {
                return Ok(None);
            }
            tx.execute(
                "UPDATE jobs SET state = 'running' WHERE id = ?1 AND state = 'queued'",
                [job],
            )?;
            Ok(Some(Lease {
                job: job.to_owned(),
                seed,
            }))
        })
    }

    /// Take the lowest queued seed of `job`.
    pub fn next(&self, job: &str) -> Result<Option<Lease>, StoreError> {
        let seed: Option<Seed> = self.db.read_sql(|c| {
            c.query_row(
                "SELECT seed FROM job_seeds WHERE job = ?1 AND state = 'queued'
                 ORDER BY seed LIMIT 1",
                [job],
                |r| r.get(0),
            )
            .optional()
        })?;
        match seed {
            Some(seed) => self.start(job, seed),
            None => Ok(None),
        }
    }

    /// The run completed.
    pub fn finish(&self, lease: Lease, now: Time) -> Result<(), StoreError> {
        self.db.write_sql(|tx| {
            tx.execute(
                "UPDATE job_seeds SET state = 'done'
                 WHERE job = ?1 AND seed = ?2 AND state = 'running'",
                params![lease.job, lease.seed],
            )?;
            tx.execute(
                "UPDATE jobs SET last_run_at = ?2 WHERE id = ?1",
                params![lease.job, now.0],
            )?;
            Ok(())
        })
    }

    /// The run failed, was refused or was cut short. The seed goes back in the queue if
    /// it has a try left, and is shown as failed if not.
    pub fn fail(&self, lease: Lease, now: Time) -> Result<SeedState, StoreError> {
        let drop_failed = self.drop_failed;
        self.db.write_sql(|tx| {
            let tries: Option<u32> = tx
                .query_row(
                    "SELECT tries FROM job_seeds
                     WHERE job = ?1 AND seed = ?2 AND state = 'running'",
                    params![lease.job, lease.seed],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(tries) = tries else {
                // Not running: put back at a restart, so this report comes too late.
                return Ok(SeedState::Queued);
            };
            tx.execute(
                "UPDATE jobs SET last_run_at = ?2 WHERE id = ?1",
                params![lease.job, now.0],
            )?;
            if drop_failed {
                // As first worded: the failed run is left out, and nothing says so.
                tx.execute(
                    "DELETE FROM job_seeds WHERE job = ?1 AND seed = ?2",
                    params![lease.job, lease.seed],
                )?;
                return Ok(SeedState::Failed);
            }
            let next = if tries < TRIES_PER_SEED {
                SeedState::Queued
            } else {
                SeedState::Failed
            };
            tx.execute(
                "UPDATE job_seeds SET state = ?3 WHERE job = ?1 AND seed = ?2",
                params![lease.job, lease.seed, next.as_str()],
            )?;
            Ok(next)
        })
    }

    /// At start: every run that was in flight when the server stopped goes back in the
    /// queue, and its try is not counted. Returns how many seeds went back.
    pub fn resume(&self) -> Result<u32, StoreError> {
        if !self.resume {
            return Ok(0);
        }
        self.db.write_sql(|tx| {
            let seeds = tx.execute(
                "UPDATE job_seeds SET state = 'queued', tries = tries - 1 WHERE state = 'running'",
                [],
            )?;
            tx.execute(
                "UPDATE jobs SET state = 'queued' WHERE kind = 'run_set' AND state = 'running'",
                [],
            )?;
            Ok(seeds as u32)
        })
    }

    /// Once every seed has an end, the job is done and reports every seed asked for.
    /// Before then, `None`.
    pub fn report(&self, job: &str, now: Time) -> Result<Option<Report>, StoreError> {
        let seeds = self.seeds(job)?;
        if seeds.is_empty()
            || seeds
                .iter()
                .any(|s| matches!(s.state, SeedState::Queued | SeedState::Running))
        {
            return Ok(None);
        }
        self.db.write_sql(|tx| {
            tx.execute(
                "UPDATE jobs SET state = 'done', last_run_at = coalesce(last_run_at, ?2)
                 WHERE id = ?1 AND state <> 'done'",
                params![job, now.0],
            )
        })?;
        let with = |want: SeedState| {
            seeds
                .iter()
                .filter(|s| s.state == want)
                .map(|s| s.seed)
                .collect()
        };
        Ok(Some(Report {
            asked: seeds.len() as u32,
            done: with(SeedState::Done),
            failed: with(SeedState::Failed),
        }))
    }

    /// The seeds of `job`, in order.
    pub fn seeds(&self, job: &str) -> Result<Vec<SeedRow>, StoreError> {
        self.db.read_sql(|c| {
            let mut q =
                c.prepare("SELECT seed, state, tries FROM job_seeds WHERE job = ?1 ORDER BY seed")?;
            let rows = q.query_map([job], |r| {
                Ok(SeedRow {
                    seed: r.get(0)?,
                    state: SeedState::parse(&r.get::<_, String>(1)?)?,
                    tries: r.get(2)?,
                })
            })?;
            rows.collect()
        })
    }

    /// The job's state: queued, running or done.
    pub fn job_state(&self, job: &str) -> Result<Option<String>, StoreError> {
        self.db.read_sql(|c| {
            c.query_row("SELECT state FROM jobs WHERE id = ?1", [job], |r| r.get(0))
                .optional()
        })
    }

    /// Every run set that is not done, oldest first, with its seeds counted by state.
    pub fn queue(&self) -> Result<Vec<QueuedJob>, StoreError> {
        self.db.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT j.id, j.state, j.subject,
                        count(s.seed) FILTER (WHERE s.state = 'queued'),
                        count(s.seed) FILTER (WHERE s.state = 'running'),
                        count(s.seed) FILTER (WHERE s.state = 'done'),
                        count(s.seed) FILTER (WHERE s.state = 'failed')
                 FROM jobs j LEFT JOIN job_seeds s ON s.job = j.id
                 WHERE j.kind = 'run_set' AND j.state <> 'done'
                 GROUP BY j.id ORDER BY j.created_at, j.id",
            )?;
            let rows = q.query_map([], |r| {
                Ok(QueuedJob {
                    id: r.get(0)?,
                    state: r.get(1)?,
                    subject: r.get(2)?,
                    queued: r.get(3)?,
                    running: r.get(4)?,
                    done: r.get(5)?,
                    failed: r.get(6)?,
                })
            })?;
            rows.collect()
        })
    }
}
