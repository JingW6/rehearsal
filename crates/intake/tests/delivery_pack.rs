//! Package 5.3 (#31): the fourth pack, deliveries from suppliers, written from the
//! published contract alone: the kernel's API and schema types, the shipped forms, the
//! column mappings and the trigger templates as their crates document them, and design
//! §03 and §04. No other pack's files were read to write it.
//!
//! - Builds 1, Done when 1 and 2: the pack loads and replays its own fixtures to tier 2
//!   under the same checks `pack add` runs, plus a check for each library point it ships
//!   that has no checker of its own (reference data, intake and triggers).
//! - Builds 5: `pack add` installs it from a folder outside the data folder, as it would
//!   any pack, and records tier 2. The same folder twice gives the same content hash.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use advisor::triggers;
use intake::packs::{self, Folder};
use kernel::api::Observer;
use kernel::nouns::{EntityId, EventType, SourceId, Time, Value};
use kernel::questions::{Log, Reading};
use kernel::schema::checks::{PointCheck, Tier, check_pack};
use kernel::schema::fixtures::{Fixtures, load_fixtures};
use kernel::schema::{Grounding, Pack, load_pack};
use serde::Deserialize;
use sources::files::{FileSource, Format, Options, pack_mappings};
use store::Db;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/delivery")
}

fn pack() -> Pack {
    load_pack(&dir(), &[]).unwrap_or_else(|e| panic!("{e}"))
}

fn time(text: &str) -> Time {
    Time::parse(text).unwrap()
}

/// The YAML files of one folder of the pack, by file name.
fn yaml_files(pack: &Pack, folder: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = fs::read_dir(pack.dir.join(folder))
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "yaml"))
                .map(|p| {
                    let name = format!("{folder}/{}", p.file_name().unwrap().to_string_lossy());
                    (name, fs::read_to_string(&p).unwrap())
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// What the manifest's `adds` lists for one of the library's points.
fn listed(pack: &Pack, point: &str) -> BTreeSet<String> {
    pack.manifest
        .adds
        .as_ref()
        .and_then(|a| a.others.get(point))
        .map(|names| names.iter().cloned().collect())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Checks for the library points this pack ships. Design §03, "Extension points": reference
// data has its origin, date, population and licence and is always grounded as assumed;
// intake asks five questions at most; a trigger fires on the fixtures where it should and
// stays silent on the rest.

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    reference: String,
    version: u32,
    about: String,
    origin: String,
    date: String,
    population: String,
    licence: String,
    grounding: Grounding,
    values: BTreeMap<String, f64>,
    used_by: Vec<String>,
}

fn reference_tables(pack: &Pack) -> Result<Vec<Reference>, Vec<String>> {
    let mut found = Vec::new();
    let mut r = Vec::new();
    for (file, text) in yaml_files(pack, "reference") {
        match serde_saphyr::from_str::<Reference>(&text) {
            Ok(t) => found.push(t),
            Err(e) => r.push(format!("{file}: {e}")),
        }
    }
    if r.is_empty() { Ok(found) } else { Err(r) }
}

fn reference_check(pack: &Pack, _: &Fixtures) -> Vec<String> {
    let tables = match reference_tables(pack) {
        Ok(t) => t,
        Err(r) => return r,
    };
    let mut r = Vec::new();
    for t in &tables {
        let at = &t.reference;
        if !at.starts_with("delivery/") || t.version == 0 {
            r.push(format!("{at}: named delivery/<name>, version from 1"));
        }
        for (what, text) in [
            ("about", &t.about),
            ("origin", &t.origin),
            ("date", &t.date),
            ("population", &t.population),
            ("licence", &t.licence),
        ] {
            if text.trim().is_empty() {
                r.push(format!("{at}: states no {what}"));
            }
        }
        if t.grounding != Grounding::Assumed {
            r.push(format!("{at}: reference data is grounded as assumed"));
        }
        if t.values.is_empty() || t.values.values().any(|v| !v.is_finite()) {
            r.push(format!("{at}: its values are finite numbers"));
        }
        for b in &t.used_by {
            match pack.schema.behaviours.get(&b.as_str().into()) {
                Some(def) if def.grounding == Grounding::Assumed => {}
                Some(_) => r.push(format!("{at}: {b} starts from it and is not assumed")),
                None => r.push(format!("{at}: {b} is not a behaviour of this pack")),
            }
        }
    }
    let held: BTreeSet<String> = tables.iter().map(|t| t.reference.clone()).collect();
    if held.is_empty() || held != listed(pack, "reference") {
        r.push(format!(
            "pack.yaml: adds.reference lists {:?}, and reference/ holds {held:?}",
            listed(pack, "reference")
        ));
    }
    r
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IntakeFile {
    intake: String,
    about: String,
    questions: Vec<String>,
    count: Vec<String>,
}

fn intake_check(pack: &Pack, _: &Fixtures) -> Vec<String> {
    let mut r = Vec::new();
    let mut held = BTreeSet::new();
    for (file, text) in yaml_files(pack, "intake") {
        let i: IntakeFile = match serde_saphyr::from_str(&text) {
            Ok(i) => i,
            Err(e) => {
                r.push(format!("{file}: {e}"));
                continue;
            }
        };
        if !pack.schema.kinds.contains_key(&i.about.as_str().into()) {
            r.push(format!("{file}: {} is not a kind of this pack", i.about));
        }
        if i.questions.is_empty() || i.questions.len() > 5 {
            r.push(format!("{file}: one to five questions"));
        }
        for e in &i.count {
            if !pack
                .full
                .event_types
                .contains_key(&EventType::new(e.as_str()))
            {
                r.push(format!("{file}: it counts {e}, which is not declared"));
            }
        }
        held.insert(i.intake);
    }
    if held.is_empty() || held != listed(pack, "intake") {
        r.push(format!(
            "pack.yaml: adds.intake lists {:?}, and intake/ holds {held:?}",
            listed(pack, "intake")
        ));
    }
    r
}

/// `fixtures/triggers.yaml`: when each trigger is read, and whom it must fire for.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TriggerCase {
    trigger: String,
    now: Time,
    read_to: Time,
    fires_for: Vec<EntityId>,
}

fn trigger_check(pack: &Pack, fixtures: &Fixtures) -> Vec<String> {
    let (loaded, mut r) = triggers::load(std::slice::from_ref(pack));
    let held: BTreeSet<String> = loaded.iter().map(|t| t.trigger.clone()).collect();
    if held.is_empty() || held != listed(pack, "triggers") {
        r.push(format!(
            "pack.yaml: adds.triggers lists {:?}, and triggers/ holds {held:?}",
            listed(pack, "triggers")
        ));
    }
    let cases: Vec<TriggerCase> = match fs::read_to_string(pack.dir.join("fixtures/triggers.yaml"))
        .map_err(|e| e.to_string())
        .and_then(|t| serde_saphyr::from_str(&t).map_err(|e| e.to_string()))
    {
        Ok(c) => c,
        Err(e) => return [r, vec![format!("fixtures/triggers.yaml: {e}")]].concat(),
    };
    for t in &loaded {
        if !cases.iter().any(|c| c.trigger == t.trigger) {
            r.push(format!(
                "{} has no case in fixtures/triggers.yaml",
                t.trigger
            ));
        }
    }
    for (n, case) in cases.iter().enumerate() {
        let Some(t) = loaded.iter().find(|t| t.trigger == case.trigger) else {
            r.push(format!(
                "trigger case {}: {} is not loaded",
                n + 1,
                case.trigger
            ));
            continue;
        };
        let log = fixtures.log(case.now, case.read_to);
        let fired: Vec<EntityId> =
            triggers::fire(t, &fixtures.world, &log.events, case.read_to, case.now)
                .into_iter()
                .map(|f| f.subject)
                .collect();
        if fired != case.fires_for {
            r.push(format!(
                "trigger case {} ({} at {}): fired for {fired:?}, expected {:?}",
                n + 1,
                case.trigger,
                case.now,
                case.fires_for
            ));
        }
    }
    r
}

fn source_check(pack: &Pack, _: &Fixtures) -> Vec<String> {
    pack_mappings(pack).err().unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Builds 1 · Done when 1 and 2

#[test]
fn the_pack_loads_with_no_kernel_change_and_replays_its_fixtures_to_tier_2() {
    let report = check_pack(
        &dir(),
        &[],
        &forms::all(),
        &[
            PointCheck {
                point: "source",
                check: &source_check,
            },
            PointCheck {
                point: "reference",
                check: &reference_check,
            },
            PointCheck {
                point: "intake",
                check: &intake_check,
            },
            PointCheck {
                point: "trigger",
                check: &trigger_check,
            },
        ],
    );
    assert_eq!(report.tier, Tier::Runs, "{:#?}", report.reasons);
    assert!(report.reasons.is_empty(), "{:#?}", report.reasons);

    // It stands on the kernel alone: no other pack is used.
    assert!(pack().manifest.uses.is_empty());
}

/// The starting lead time is the reference table, not a figure made up in the behaviour:
/// its chance of arriving and its stated range are the table's values.
#[test]
fn the_assumed_lead_time_is_pinned_to_its_reference_table() {
    let pack = pack();
    let tables = reference_tables(&pack).unwrap_or_else(|r| panic!("{r:#?}"));
    let table = tables
        .iter()
        .find(|t| t.reference == "delivery/lead_time_slip_2026")
        .expect("the lead-time table");
    let def = &pack.schema.behaviours[&"delivery/lead_time-v1".into()];
    assert_eq!(def.grounding, Grounding::Assumed);
    assert_eq!(table.used_by, vec!["delivery/lead_time-v1".to_owned()]);
    let range = def.assumed.as_ref().expect("an assumed range");
    assert_eq!(range.param, "delay");
    assert_eq!(
        (range.low, range.best, range.high, range.sure),
        (
            table.values["low_days"],
            table.values["best_days"],
            table.values["high_days"],
            table.values["sure"],
        )
    );
    assert_eq!(
        def.params.get("chance"),
        Some(&Value::Number(table.values["arrives_share"]))
    );
}

/// The exports the pack's layouts read become exactly the events its fixtures settle on,
/// the same twice over, and a date question settles from them.
#[test]
fn its_exports_read_into_the_events_its_questions_settle_on() {
    let pack = pack();
    let fixtures = load_fixtures(&pack).unwrap_or_else(|r| panic!("{r:#?}"));
    let mappings = pack_mappings(&pack).unwrap_or_else(|r| panic!("{r:#?}"));
    assert_eq!(mappings.len(), 3);
    let mut imported = Vec::new();
    for m in mappings {
        let name = m
            .source
            .rsplit('/')
            .next()
            .unwrap()
            .trim_end_matches("_csv")
            .to_owned();
        let read = || {
            FileSource::new(
                SourceId::new(m.source.as_str()),
                pack.dir.join(format!("fixtures/exports/{name}.csv")),
                Format::Table(Box::new(m.clone())),
                time("2026-12-05T00:00:00Z"),
            )
            .with_options(Options {
                zone: Some("UTC".into()),
                ..Options::default()
            })
            .import()
            .unwrap_or_else(|r| panic!("{r}"))
        };
        let (first, second) = (read(), read());
        assert_eq!(first, second, "{name}: two reads differ");
        assert!(!first.events.is_empty(), "{name}: no rows read");
        imported.extend(first.events);
    }

    // Each imported event is one of the fixture world's, field for field: the fields its
    // type declares, leaving out what the importer adds about the file.
    let shape =
        |kind: &EventType, at: Time, entities: &[EntityId], fields: &BTreeMap<String, Value>| {
            let declared = &pack.full.event_types[kind].fields;
            let fields: BTreeMap<String, Value> = fields
                .iter()
                .filter(|(k, _)| declared.contains_key(*k))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let entities: BTreeSet<EntityId> = entities.iter().cloned().collect();
            (kind.clone(), at, entities, fields)
        };
    let mut from_files: Vec<_> = imported
        .iter()
        .map(|e| shape(&e.kind, e.at, &e.entities, &e.fields))
        .collect();
    let mut in_world: Vec<_> = fixtures
        .events
        .iter()
        .filter(|e| e.kind.as_str() != "delivery/cancelled")
        .map(|e| shape(&e.kind, e.at, &e.entities, &e.fields))
        .collect();
    from_files.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    in_world.sort_by(|a, b| format!("{a:?}").cmp(&format!("{b:?}")));
    assert_eq!(from_files, in_world);

    // "Received within 14 days?" and "how many days?" settle from the receipts export.
    let log = Log {
        events: imported,
        read_to: time("2026-09-20T00:00:00Z"),
        now: time("2026-09-20T00:00:00Z"),
    };
    let po101 = EntityId::new("po-101");
    let placed = time("2026-09-02T10:00:00Z");
    let read = |template: &str| {
        pack.schema.questions[&template.into()]
            .fill(po101.clone(), placed, Vec::new())
            .predicate_observer()
            .expect("settled by a kernel predicate")
            .read(&log)
    };
    assert!(matches!(
        read("delivery/received_by-v1"),
        Reading::Value { value: Value::Text(ref t), .. } if t == "yes"
    ));
    assert!(matches!(
        read("delivery/lead_days-v1"),
        Reading::Value { value: Value::Number(n), .. } if n == 6.0
    ));
}

// ---------------------------------------------------------------------------
// Builds 5

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &dest);
        } else {
            fs::copy(entry.path(), dest).unwrap();
        }
    }
}

#[test]
fn pack_add_installs_it_from_outside_at_tier_2() {
    let data = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    copy(&dir(), outside.path());
    let db = Db::create(data.path()).unwrap();

    let (name, hash) = packs::add(&db, Folder::copy(&db, outside.path()).unwrap(), &[])
        .unwrap_or_else(|e| panic!("{e:#}"));
    assert_eq!(name, "delivery");
    let installed = load_pack(&data.path().join("packs/delivery"), &[]).unwrap();
    let listed = packs::list(&db, &installed.schema).unwrap();
    let row = listed
        .iter()
        .find(|p| p.name == "delivery")
        .expect("listed");
    assert_eq!(
        (row.version.as_str(), row.tier),
        ("0.1.0", 2),
        "{}",
        row.detail
    );
    assert!(row.detail.ends_with("data only"), "{}", row.detail);

    let (_, again) = packs::add(&db, Folder::copy(&db, outside.path()).unwrap(), &[])
        .unwrap_or_else(|e| panic!("{e:#}"));
    assert_eq!(again, hash);
}
