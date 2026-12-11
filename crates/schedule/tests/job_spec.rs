//! `[Job]` on the real job table: the three properties of `spec/tla/Job.tla`, searched by
//! the harness of package 0.3 over a real data folder. Each first-wording test fails with
//! its switch on and passes with it off (Done when 2: a crash in the middle of a job
//! resumes at restart, and no seed is dropped without being reported).
//!
//! A crash closes the database and drops every lease, as the workers holding them would
//! die with the server. A restart opens the data folder again and calls
//! [`JobTable::resume`], as the server does at start.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use schedule::{FirstWording, JobTable, Lease, SeedState};
use spec::job::{Config, Observation, Property, RunState, Seed, System, check};
use store::Db;
use support::*;

const JOB: &str = "compare-atlas";

struct Real {
    root: PathBuf,
    /// None while the server is down.
    db: Option<Db>,
    flaws: Vec<FirstWording>,
    seeds: usize,
    /// The leases held by this server's workers.
    leases: BTreeMap<Seed, Lease>,
    /// Times each seed was started, as seen from outside: a seed that went from queued
    /// to running.
    starts: Vec<u32>,
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        let db = copied("job-spec");
        let root = db.root().to_path_buf();
        JobTable::new(&db)
            .create(JOB, config.seeds as u32, None, None, now())
            .unwrap();
        Real {
            root,
            db: Some(db),
            flaws: flaws.to_vec(),
            seeds: config.seeds,
            leases: BTreeMap::new(),
            starts: vec![0; config.seeds],
        }
    }

    fn table(&self) -> Option<JobTable<'_>> {
        let db = self.db.as_ref()?;
        Some(JobTable::as_first_worded(db, &self.flaws))
    }

    fn seed_states(&self, db: &Db) -> BTreeMap<Seed, (SeedState, u32)> {
        JobTable::new(db)
            .seeds(JOB)
            .unwrap()
            .into_iter()
            .map(|s| (s.seed as Seed, (s.state, s.tries)))
            .collect()
    }
}

fn now() -> kernel::nouns::Time {
    t("2026-12-01T09:00:00Z")
}

impl Drop for Real {
    fn drop(&mut self) {
        self.db = None;
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl System for Real {
    fn start(&mut self, s: Seed) {
        let Some(table) = self.table() else { return };
        if let Some(lease) = table.start(JOB, s as u32).unwrap() {
            self.starts[s] += 1;
            self.leases.insert(s, lease);
        }
    }

    fn finish(&mut self, s: Seed) {
        let Some(lease) = self.leases.remove(&s) else {
            return;
        };
        if let Some(table) = self.table() {
            table.finish(lease, now()).unwrap();
        }
    }

    fn fail(&mut self, s: Seed) {
        let Some(lease) = self.leases.remove(&s) else {
            return;
        };
        if let Some(table) = self.table() {
            table.fail(lease, now()).unwrap();
        }
    }

    fn crash(&mut self) {
        self.leases.clear();
        self.db = None;
    }

    fn restart(&mut self) {
        if self.db.is_none() {
            let db = Db::open(&self.root).unwrap();
            JobTable::as_first_worded(&db, &self.flaws)
                .resume()
                .unwrap();
            self.db = Some(db);
        }
    }

    fn report(&mut self) {
        if let Some(table) = self.table() {
            table.report(JOB, now()).unwrap();
        }
    }

    fn observe(&self) -> Observation {
        // Read the data folder as it is on disk, whether or not the server is up.
        let reopened;
        let db = match &self.db {
            Some(db) => db,
            None => {
                reopened = Db::open(&self.root).unwrap();
                &reopened
            }
        };
        let seeds = self.seed_states(db);
        let runs = (0..self.seeds)
            .map(|s| match seeds.get(&s) {
                None => RunState::Dropped,
                Some((SeedState::Queued, _)) => RunState::Queued,
                Some((SeedState::Running, _)) => RunState::Running,
                Some((SeedState::Done, _)) => RunState::Done,
                Some((SeedState::Failed, _)) => RunState::Failed,
            })
            .collect();
        let finished = JobTable::new(db).job_state(JOB).unwrap().as_deref() == Some("done");
        let with = |want: SeedState| -> BTreeSet<Seed> {
            if !finished {
                return BTreeSet::new();
            }
            seeds
                .iter()
                .filter(|(_, (state, _))| *state == want)
                .map(|(s, _)| *s)
                .collect()
        };
        Observation {
            runs,
            tries: self.starts.clone(),
            finished,
            counted: with(SeedState::Done),
            shown_failed: with(SeedState::Failed),
        }
    }
}

macro_rules! first_wording {
    ($name:ident, $flaw:ident, $property:ident) => {
        #[test]
        fn $name() {
            let config = Config::written();
            let property = [Property::$property];
            let found = check(&config, &property, |c| Real::new(c, &[FirstWording::$flaw]))
                .expect_err(concat!(
                    "with ",
                    stringify!($flaw),
                    " on, the search must break ",
                    stringify!($property)
                ));
            assert_eq!(found.property, stringify!($property), "{found}");
            println!("{found}");

            if let Err(found) = check(&config, &property, |c| Real::new(c, &[])) {
                panic!(
                    "with the switch off, {} must hold:\n{found}",
                    stringify!($property)
                );
            }
        }
    };
}

first_wording!(
    a_failed_run_dropped_from_the_shares,
    DropFailed,
    NoSilentDrop
);
first_wording!(a_restart_that_leaves_runs_in_flight, NoResume, Finishes);

#[test]
fn every_property_holds_on_the_corrected_rules() {
    if let Err(found) = check(&Config::fixed(), Property::ALL, |c| Real::new(c, &[])) {
        panic!("the corrected rules must hold on the job table:\n{found}");
    }
}
