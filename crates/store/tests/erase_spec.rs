//! `[Erase]` on the real store: the four properties of `spec/tla/Erase.tla`, searched by
//! the harness of package 0.3 over a real data folder. Each test fails with its
//! first-wording switch on and passes with it off.
//!
//! The specification's places map onto the copies this store keeps outside the rows:
//! history is a snapshot of the database, and the cache is a blob attached to a record.
//! The full-text index and the vector table are copies inside the database; erasure
//! clears them with the rows (`tests/erase.rs` scans them byte by byte).

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use kernel::api::{LogId, Row, Store};
use kernel::nouns::{EntityId, Span, Time};
use spec::erase::{
    Config, Kind, Observation, Person, Place, Property, Row as SpecRow, RunRecord, System, check,
};
use store::{Db, FirstWording, Target};
use support::*;

fn id_of(p: Person) -> String {
    format!("people/person-{p}")
}

fn person_of(id: &str) -> Option<Person> {
    id.strip_prefix("people/person-")?.parse().ok()
}

/// What `person-N` looks like on disk; no other text holds it.
fn mark(p: Person) -> Vec<u8> {
    format!("person-{p}").into_bytes()
}

struct Real {
    db: Db,
    root: PathBuf,
    people: usize,
    clock: Time,
    next: u32,
    flaws: Vec<FirstWording>,
    /// Who each snapshot file names, by its length and modified time.
    scanned: std::cell::RefCell<BTreeMap<PathBuf, Scan>>,
}

/// A snapshot file's length, modified time, and who it names.
type Scan = (u64, SystemTime, BTreeSet<Person>);

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        let db = fresh("erase-spec");
        Real {
            root: db.root().to_path_buf(),
            db,
            people: config.people,
            clock: t("2026-03-01T08:00:00Z"),
            next: 0,
            flaws: flaws.to_vec(),
            scanned: Default::default(),
        }
    }

    fn tick(&mut self) -> Time {
        self.clock = self.clock.plus(Span(60));
        self.next += 1;
        self.clock
    }

    /// The person's latest record that still names them.
    fn record_of(&self, p: Person) -> Option<String> {
        self.db
            .read_sql(|c| {
                c.query_row(
                    "SELECT id FROM observed o WHERE EXISTS
                       (SELECT 1 FROM json_each(o.entities) WHERE value = ?1)
                     ORDER BY seq DESC LIMIT 1",
                    [id_of(p)],
                    |r| r.get(0),
                )
                .map(Some)
                .or_else(|e| match e {
                    store::rusqlite::Error::QueryReturnedNoRows => Ok(None),
                    e => Err(e),
                })
            })
            .unwrap()
    }

    fn has_content(&self, p: Person) -> bool {
        self.record_of(p).is_some()
            || self
                .db
                .read_sql(|c| {
                    c.query_row(
                        "SELECT count(*) FROM forecasts WHERE subject = ?1",
                        [id_of(p)],
                        |r| r.get::<_, i64>(0),
                    )
                })
                .unwrap()
                > 0
    }

    fn names(&self, bytes: &[u8]) -> BTreeSet<Person> {
        (0..self.people)
            .filter(|p| contains(bytes, &mark(*p)))
            .collect()
    }

    fn snapshot_names(&self, path: &PathBuf) -> BTreeSet<Person> {
        let meta = fs::metadata(path).unwrap();
        let stamp = (meta.len(), meta.modified().unwrap());
        let mut scanned = self.scanned.borrow_mut();
        if let Some((len, modified, who)) = scanned.get(path)
            && (*len, *modified) == stamp
        {
            return who.clone();
        }
        let who = self.names(&fs::read(path).unwrap());
        scanned.insert(path.clone(), (stamp.0, stamp.1, who.clone()));
        who
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl System for Real {
    fn add(&mut self, p: Person, kind: Kind) {
        let at = self.tick();
        let who = id_of(p);
        match kind {
            Kind::Event => {
                let id = format!("e-{}", self.next);
                let words = format!("a note on person-{p}");
                append_event(&self.db, LogId::Observed, &note(&id, at, &[&who], &words));
            }
            Kind::Forecast => {
                self.db
                    .append(
                        LogId::Ledger,
                        at,
                        &[Row::Forecast(forecast(&who, at))],
                        None,
                    )
                    .unwrap();
            }
            Kind::Score => {
                scored(&self.db, &who, at);
            }
        }
    }

    fn copy(&mut self, p: Person, place: Place) {
        let at = self.tick();
        match place {
            Place::GitHistory => {
                self.db.snapshot(at).unwrap();
            }
            Place::ResponseCache => {
                if let Some(record) = self.record_of(p) {
                    let reply = format!("a cached reply about person-{p} at {at}");
                    self.db
                        .attach(&kernel::nouns::EventId::new(record), reply.as_bytes())
                        .unwrap();
                }
            }
        }
    }

    fn run(&mut self, p: Person) {
        if self.has_content(p) {
            let at = self.tick();
            let wording = format!("ask person-{p}");
            self.db
                .record_run(&frame(at), &choice(&id_of(p), &wording), 0, at)
                .unwrap();
        }
    }

    fn forget(&mut self, p: Person) {
        self.tick();
        let target = Target::Entity(EntityId::new(id_of(p)));
        self.db.erase_as_first_worded(&target, &self.flaws).unwrap();
    }

    fn observe(&self) -> Observation {
        let who = |s: Option<String>| s.as_deref().and_then(person_of);
        let rows = self
            .db
            .read_sql(|c| {
                let mut rows = Vec::new();
                let mut q = c.prepare("SELECT seq, entities FROM observed ORDER BY seq")?;
                for r in q.query_map([], |r| Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?)))? {
                    let (seq, entities) = r?;
                    let named: Vec<String> = serde_json::from_str(&entities).unwrap();
                    rows.push(SpecRow {
                        id: seq * 2,
                        who: who(named.into_iter().next()),
                        kind: Kind::Event,
                    });
                }
                let mut q = c.prepare("SELECT seq, subject FROM forecasts ORDER BY seq")?;
                for r in q.query_map([], |r| Ok((r.get::<_, u32>(0)?, r.get(1)?)))? {
                    let (seq, subject) = r?;
                    rows.push(SpecRow {
                        id: seq * 2 + 1,
                        who: who(subject),
                        kind: Kind::Forecast,
                    });
                }
                let mut q = c.prepare(
                    "SELECT s.seq, f.subject FROM scores s
                     LEFT JOIN forecasts f ON f.id = s.forecast ORDER BY s.seq",
                )?;
                for r in q.query_map([], |r| Ok((r.get::<_, u32>(0)?, r.get(1)?)))? {
                    let (seq, subject) = r?;
                    rows.push(SpecRow {
                        id: seq * 2 + 1,
                        who: who(subject),
                        kind: Kind::Score,
                    });
                }
                Ok(rows)
            })
            .unwrap();

        let mut copies = BTreeSet::new();
        for snap in self.db.snapshots().unwrap() {
            for p in self.snapshot_names(&snap) {
                copies.insert((p, Place::GitHistory));
            }
        }
        if let Ok(blobs) = fs::read_dir(self.root.join("blobs")) {
            for blob in blobs {
                for p in self.names(&fs::read(blob.unwrap().path()).unwrap()) {
                    copies.insert((p, Place::ResponseCache));
                }
            }
        }

        let runs = self
            .db
            .runs()
            .unwrap()
            .into_iter()
            .map(|r| RunRecord {
                who: r.subject.as_ref().and_then(|s| person_of(s.as_str())),
                replayable: r.replayable,
            })
            .collect();
        Observation { rows, copies, runs }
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

first_wording!(append_only_keeps_the_text, AppendOnly, NothingLeft);
first_wording!(a_plain_delete_loses_rows, DeleteRows, RowsStay);
first_wording!(copies_remain_after_a_delete, CopiesRemain, NothingLeft);
first_wording!(runs_stay_replayable, RunsStayReplayable, ReplayHonest);

#[test]
fn every_property_holds_on_the_corrected_rules() {
    if let Err(found) = check(&Config::fixed(), Property::ALL, |c| Real::new(c, &[])) {
        panic!("the corrected rules must hold on the store:\n{found}");
    }
}
