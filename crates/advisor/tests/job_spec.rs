//! `[Job]` on the run sets: the three properties of `spec/tla/Job.tla`, searched by the
//! harness of package 0.3 over a real data folder and the real runner (Done when 1: a
//! failed run is retried on its seed, then shown; Done when 3: no seed is dropped without
//! appearing in the failed share).
//! Each first-wording test fails with its switch on and passes with it off.
//!
//! The job is planned on the world with a voiced reply. Finishing a seed plays its run in
//! the pack's own world, where the reply is assumed and needs no model; failing one plays
//! it in the voiced world with no model open, so the run cannot be built and fails, as a
//! run whose call failed twice does. (That a failed call is retried on its seed through
//! the gateway is shown in `run_sets.rs`; here every action stays as cheap as the job
//! table's own, since the search makes tens of thousands.) What counts is what the result
//! shows: a seed is counted when a choice shows it among its runs, and shown as failed
//! when the failed share lists it. A crash closes the database and drops every lease; a
//! restart opens it again and resumes, as the server does at start.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use advisor::runs::{FirstWording, Runner, Runs};
use kernel::engine::World;
use schedule::{JobTable, Lease, SeedState};
use spec::job::{Config, Observation, Property, RunState, Seed, System, check};
use store::Db;
use support::*;

const JOB: &str = "compare-send";

/// The world the job is planned on, and where a run fails: a voiced reply.
fn voiced_world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(voiced)
}

/// Where a run finishes: the pack's assumed reply.
fn pack_world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| people().0)
}

/// A data folder with the observed log and the job made, copied from one made once per
/// seed count.
fn copied(seeds: usize) -> PathBuf {
    static TEMPLATES: Mutex<BTreeMap<usize, PathBuf>> = Mutex::new(BTreeMap::new());
    let template = TEMPLATES
        .lock()
        .unwrap()
        .entry(seeds)
        .or_insert_with(|| {
            let db = folder("job-template");
            let root = db.root().to_path_buf();
            let runner = Runner::new(&db, voiced_world()).unwrap();
            let mut a = ask(&["person_send_now"]);
            a.runs = Runs {
                first: seeds as u32,
                max: seeds as u32,
            };
            runner.create(JOB, &a, now()).unwrap();
            drop(runner);
            drop(db);
            root
        })
        .clone();
    let root = scratch("job-spec");
    fs::create_dir_all(&root).unwrap();
    fs::copy(
        template.join(store::folder::DB_FILE),
        root.join(store::folder::DB_FILE),
    )
    .unwrap();
    root
}

struct Real {
    root: PathBuf,
    /// None while the server is down.
    db: Option<Arc<Db>>,
    flaws: Vec<FirstWording>,
    seeds: usize,
    leases: BTreeMap<Seed, Lease>,
    /// Times each seed was started, as seen from outside.
    starts: Vec<u32>,
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        let root = copied(config.seeds);
        Real {
            db: Some(Arc::new(Db::open(&root).unwrap())),
            root,
            flaws: flaws.to_vec(),
            seeds: config.seeds,
            leases: BTreeMap::new(),
            starts: vec![0; config.seeds],
        }
    }

    fn with<T>(&self, db: &Db, world: &World, f: impl FnOnce(&Runner) -> T) -> T {
        let runner = Runner::new(db, world).unwrap().as_first_worded(&self.flaws);
        f(&runner)
    }

    fn play(&mut self, s: Seed, world: &World) {
        let Some(lease) = self.leases.remove(&s) else {
            return;
        };
        let Some(db) = self.db.clone() else { return };
        self.with(&db, world, |r| r.play(lease, now()).unwrap());
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        self.db = None;
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl System for Real {
    fn start(&mut self, s: Seed) {
        let Some(db) = self.db.clone() else { return };
        if let Some(lease) = self.with(&db, pack_world(), |r| r.take(JOB, s as u32).unwrap()) {
            self.starts[s] += 1;
            self.leases.insert(s, lease);
        }
    }

    fn finish(&mut self, s: Seed) {
        self.play(s, pack_world());
    }

    fn fail(&mut self, s: Seed) {
        self.play(s, voiced_world());
    }

    fn crash(&mut self) {
        self.leases.clear();
        self.db = None;
    }

    fn restart(&mut self) {
        if self.db.is_none() {
            let db = Arc::new(Db::open(&self.root).unwrap());
            self.with(&db, pack_world(), |r| r.resume().unwrap());
            self.db = Some(db);
        }
    }

    fn report(&mut self) {
        let Some(db) = self.db.clone() else { return };
        self.with(&db, pack_world(), |r| r.settle(JOB, now()).unwrap());
    }

    fn observe(&self) -> Observation {
        // Read the data folder as it is on disk, whether or not the server is up.
        let db = match &self.db {
            Some(db) => db.clone(),
            None => Arc::new(Db::open(&self.root).unwrap()),
        };
        let table = JobTable::new(&db);
        let states: BTreeMap<Seed, SeedState> = table
            .seeds(JOB)
            .unwrap()
            .into_iter()
            .map(|s| (s.seed as Seed, s.state))
            .collect();
        let runs = (0..self.seeds)
            .map(|s| match states.get(&s) {
                None => RunState::Dropped,
                Some(SeedState::Queued) => RunState::Queued,
                Some(SeedState::Running) => RunState::Running,
                Some(SeedState::Done) => RunState::Done,
                Some(SeedState::Failed) => RunState::Failed,
            })
            .collect();
        let finished = table.job_state(JOB).unwrap().as_deref() == Some("done");
        let (mut counted, mut shown_failed) = (BTreeSet::new(), BTreeSet::new());
        if finished {
            let shown = self.with(&db, pack_world(), |r| r.shown(JOB, now()).unwrap());
            for c in &shown.choices {
                counted.extend(c.seeds_done.iter().map(|s| *s as Seed));
                shown_failed.extend(c.seeds_failed.iter().map(|s| *s as Seed));
            }
        }
        Observation {
            runs,
            tries: self.starts.clone(),
            finished,
            counted,
            shown_failed,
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
    a_failed_run_left_out_of_the_shares,
    DropFailed,
    NoSilentDrop
);
first_wording!(a_restart_that_leaves_runs_in_flight, NoResume, Finishes);

#[test]
fn every_property_holds_on_the_run_sets() {
    if let Err(found) = check(&Config::fixed(), Property::ALL, |c| Real::new(c, &[])) {
        panic!("the corrected rules must hold on the run sets:\n{found}");
    }
}
