//! `[Erase]` on the whole data folder (package 6.3, done when 1): the four properties of
//! `spec/tla/Erase.tla`, searched by the harness of package 0.3 over a real folder,
//! through the erasure `rehearsal forget` runs. Each test fails with its first-wording
//! switch on and passes with it off.
//!
//! The store carries the same properties on its own rows (`crates/store/tests/
//! erase_spec.rs`). Here the specification's places are the copies outside the store
//! that this package erases: history is a snapshot and the person's entity file with its
//! recorded versions, and the cache is the gateway's cache of model replies.

#[path = "../../store/tests/support/mod.rs"]
mod support;

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use kernel::api::{LogId, Row, Store};
use kernel::nouns::{EntityId, Span, Time};
use privacy::erase::{self, FirstWording, Subject};
use spec::erase::{
    Config, Kind, Observation, Person, Place, Property, Row as SpecRow, RunRecord, System, check,
};
use store::Db;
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
}

impl Real {
    fn new(config: &Config, flaws: &[FirstWording]) -> Real {
        let db = fresh("privacy-erase-spec");
        db.write_sql(|tx| {
            tx.execute_batch(
                "CREATE TABLE gateway_cache (key TEXT PRIMARY KEY, prompt TEXT NOT NULL,
                   model TEXT NOT NULL, seed INTEGER NOT NULL, text TEXT NOT NULL,
                   finish_reason TEXT NOT NULL, stored_at INTEGER NOT NULL);
                 CREATE TABLE intake_versions (seq INTEGER PRIMARY KEY, object TEXT NOT NULL,
                   file TEXT, body TEXT NOT NULL, recorded_at INTEGER NOT NULL);",
            )
        })
        .unwrap();
        Real {
            root: db.root().to_path_buf(),
            db,
            people: config.people,
            clock: t("2026-03-01T08:00:00Z"),
            next: 0,
            flaws: flaws.to_vec(),
        }
    }

    fn tick(&mut self) -> Time {
        self.clock = self.clock.plus(Span(60));
        self.next += 1;
        self.clock
    }

    fn has_content(&self, p: Person) -> bool {
        self.db
            .read_sql(|c| {
                c.query_row(
                    "SELECT (SELECT count(*) FROM observed o WHERE EXISTS
                       (SELECT 1 FROM json_each(o.entities) WHERE value = ?1))
                     + (SELECT count(*) FROM forecasts WHERE subject = ?1)",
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

    fn rows_naming(&self, sql: &str) -> BTreeSet<Person> {
        let texts: Vec<String> = self
            .db
            .read_sql(|c| {
                let mut q = c.prepare(sql)?;
                q.query_map([], |r| r.get(0))?.collect()
            })
            .unwrap();
        texts
            .iter()
            .flat_map(|t| self.names(t.as_bytes()))
            .collect()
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
        let who = id_of(p);
        match place {
            Place::GitHistory => {
                // The entity file, its recorded version, and a snapshot that holds both.
                let file = format!("person-{p}.yaml");
                let body = format!(r#"{{"name":"person-{p}","entity":{{"id":"{who}"}}}}"#);
                fs::write(self.root.join("kinds").join(&file), &body).unwrap();
                self.db
                    .write_sql(|tx| {
                        tx.execute(
                            "INSERT INTO intake_versions (object, file, body, recorded_at)
                             VALUES (?1, ?2, ?3, ?4)",
                            store::rusqlite::params![format!("entity:{who}"), file, body, at.0],
                        )
                    })
                    .unwrap();
                self.db.snapshot(at).unwrap();
            }
            Place::ResponseCache => {
                self.db
                    .write_sql(|tx| {
                        tx.execute(
                            "INSERT INTO gateway_cache VALUES (?1, ?2, 'local', 1, 'a reply', 'stop', ?3)",
                            store::rusqlite::params![
                                format!("k-{}", self.next),
                                format!("what will person-{p} say?"),
                                at.0
                            ],
                        )
                    })
                    .unwrap();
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
        let at = self.tick();
        let who = Subject::Person(vec![EntityId::new(id_of(p))]);
        erase::erase_as_first_worded(&self.db, &who, at, &self.flaws).unwrap();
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
        let mut history = self.rows_naming("SELECT body FROM intake_versions");
        for snap in self.db.snapshots().unwrap() {
            history.extend(self.names(&fs::read(snap).unwrap()));
        }
        for file in fs::read_dir(self.root.join("kinds")).unwrap() {
            history.extend(self.names(&fs::read(file.unwrap().path()).unwrap()));
        }
        copies.extend(history.into_iter().map(|p| (p, Place::GitHistory)));
        copies.extend(
            self.rows_naming("SELECT prompt FROM gateway_cache")
                .into_iter()
                .map(|p| (p, Place::ResponseCache)),
        );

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
        panic!("the corrected rules must hold on the whole folder:\n{found}");
    }
}
