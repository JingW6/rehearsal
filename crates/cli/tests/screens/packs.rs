//! #36. The real binary, its install records, and the set-up keys used by scoring.
use super::*;
use kernel::api::{LogId, Row, Store};
use kernel::engine::Frame;
use kernel::ledger::{
    Forecast, Loss, Origin, Resolution, Resolved, Rule, Score, SettledBy, SetupKey,
};
use kernel::nouns::Value;
use kernel::questions::Distribution;

fn fresh(name: &str) -> Folder {
    Folder {
        root: scratch(name),
        exe: env!("CARGO_BIN_EXE_rehearsal").into(),
    }
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../server/tests/fixtures/packs/plan")
}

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

fn edit(dir: &Path, file: &str, before: &str, after: &str) {
    let path = dir.join(file);
    let s = fs::read_to_string(&path).unwrap();
    assert!(s.contains(before));
    fs::write(path, s.replace(before, after)).unwrap();
}

fn add(root: &Path, from: &Path) -> Output {
    rehearsal(root, &["pack", "add", from.to_str().unwrap()])
}

fn world(root: &Path) -> serde_json::Value {
    let f = folder::read_server_file(root).unwrap();
    let (code, _, body) = get(
        f.port,
        "/view/world",
        &[("Authorization", format!("Bearer {}", f.token))],
    );
    assert_eq!(code, 200, "{}", String::from_utf8_lossy(&body));
    serde_json::from_slice::<serde_json::Value>(&body).unwrap()["panels"].clone()
}

fn pin(db: &Db, name: &str) -> String {
    db.read_sql(|c| {
        c.query_row(
            "SELECT content_hash FROM pack_pins WHERE pack=?",
            [name],
            |r| r.get(0),
        )
    })
    .unwrap()
}

#[test]
fn first_start_ships_packs_and_loose_kinds_never_replace_them() {
    let f = fresh("shipped");
    fs::create_dir_all(f.root.join("kinds")).unwrap();
    fs::write(
        f.root.join("kinds/person.yaml"),
        "kind: person\nabout: a contact, such as a supplier\n",
    )
    .unwrap();
    ok(rehearsal(&f.root, &["up"]));
    let db = Db::open(&f.root).unwrap();
    let hash = pin(&db, "people");
    assert_eq!(hash.len(), 64);
    assert_eq!(
        fs::read(f.root.join("packs/people/kinds/person.yaml")).unwrap(),
        include_bytes!("../../../../packs/people/kinds/person.yaml")
    );
    let view = world(&f.root);
    let kinds = view["kinds"]["data"]["items"].as_array().unwrap();
    assert!(
        kinds
            .iter()
            .any(|k| k["name"] == "people/person" && k["about"] != "a contact, such as a supplier")
    );
    assert!(
        kinds
            .iter()
            .any(|k| k["name"] == "yours/person" && k["about"] == "a contact, such as a supplier")
    );
    let items = view["packs"]["data"]["items"].as_array().unwrap();
    assert!(
        items
            .iter()
            .any(|k| k["name"] == "people" && k["tier"] == 2)
    );
    assert!(items.iter().any(|k| k["name"] == "yours" && k["tier"] == 1));
    ok(rehearsal(&f.root, &["pack", "remove", "people"]));
    ok(rehearsal(&f.root, &["down"]));
    ok(rehearsal(&f.root, &["up"]));
    assert!(db.archived_packs().unwrap().contains("people"));
    assert_eq!(pin(&db, "people"), hash);
    assert!(
        server::wire::world(&db)
            .unwrap()
            .schema
            .kinds
            .contains_key(&"people/person".into())
    );
}

#[test]
fn refuses_incompatible_or_unsafe_folders_before_publishing_any_files() {
    let f = fresh("rejected");
    let src = scratch("bad-pack");
    copy(&fixture(), &src);
    edit(&src, "pack.yaml", ">=0.1 <0.2", ">=71");
    let out = add(&f.root, &src);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("kernel"),
        "{out:?}"
    );
    assert!(!f.root.join("packs/plan").exists());
    edit(&src, "pack.yaml", ">=71", ">=0.1 <0.2");
    edit(&src, "kinds/person.yaml", "plan/person", "people/person");
    assert!(!add(&f.root, &src).status.success());
    assert!(!f.root.join("packs/plan").exists());
    edit(&src, "kinds/person.yaml", "people/person", "plan/person");
    edit(
        &src,
        "fixtures/run.yaml",
        "expected-run.json",
        "../../pack.yaml",
    );
    assert!(!add(&f.root, &src).status.success());
    assert!(!f.root.join("packs/plan").exists());
    #[cfg(unix)]
    {
        edit(
            &src,
            "fixtures/run.yaml",
            "../../pack.yaml",
            "expected-run.json",
        );
        std::os::unix::fs::symlink(&fixture(), src.join("linked")).unwrap();
        assert!(!add(&f.root, &src).status.success());
        assert!(!f.root.join("packs/plan").exists());
    }
}

fn badges(db: &Db) -> BTreeMap<String, (String, u8)> {
    db.read_sql(|c| {
        c.prepare("SELECT template, setup, tier FROM pack_badges WHERE pack='plan'")?
            .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
            .collect()
    })
    .unwrap()
}

// Thirty settled forecasts under each of the production loop's two keys.
fn earn(db: &Db) {
    let found = server::wire::Loop::read(db).unwrap();
    let mut rows = vec![];
    for q in found
        .world
        .schema
        .questions
        .values()
        .filter(|q| q.question.as_str().starts_with("plan/"))
    {
        let setup = SetupKey::for_template(
            &found.world.schema,
            &q.question,
            &found.scoring().observer_keys,
            None,
            None,
        )
        .unwrap();
        for i in 1..=30 {
            let at = Time(i);
            let subject = if q.observer.is_some() {
                "maya"
            } else {
                "atlas"
            };
            let question = q.fill(subject.into(), at, vec![]);
            let frame = Frame {
                as_of: at,
                recorded_at: Time(31),
                horizon: question.due,
                seed: 1,
                setup: setup.clone(),
            };
            let dist = Distribution::Outcomes([("yes".into(), 0.9), ("no".into(), 0.1)].into());
            let f = Forecast::new(question, frame, dist, Origin::Shadow, Time(31));
            let r = Resolution {
                id: format!("r-{}", f.id),
                forecast: f.id.clone(),
                found: Resolved::Value(Value::Text("yes".into())),
                by: SettledBy::Rule,
                cites: vec![],
                as_of: at,
                recorded_at: Time(31),
            };
            let score = Score {
                id: format!("s-{}", f.id),
                forecast: f.id.clone(),
                of: r.id.clone(),
                rule: Rule::Brier,
                value: Loss::Number(0.01),
                baselines: ["global_base_rate", "past_frequency", "last_outcome"]
                    .map(|k| (k.into(), Loss::Number(0.25)))
                    .into(),
                setup: setup.digest(),
                recorded_at: Time(31),
            };
            rows.extend([Row::Forecast(f), Row::Resolution(r), Row::Score(score)]);
        }
    }
    db.append(LogId::Ledger, Time(31), &rows, None).unwrap();
}

#[test]
fn upgrade_restarts_only_the_changed_template_and_disables_code() {
    let f = fresh("upgrade");
    let src = scratch("editable-pack");
    copy(&fixture(), &src);
    edit(
        &src,
        "pack.yaml",
        "code: none",
        "code: '[{component: example, hash: invented}]'",
    );
    let first = ok(add(&f.root, &src));
    let db = Db::open(&f.root).unwrap();
    let hash = pin(&db, "plan");
    assert!(first.contains(&hash));
    ok(add(&f.root, &src));
    assert_eq!(pin(&db, "plan"), hash);
    let code = || {
        db.read_sql(|c| {
            c.query_row(
                "SELECT has_code,code_allowed,kernel FROM pack_pins WHERE pack='plan'",
                [],
                |r| {
                    Ok((
                        r.get::<_, bool>(0)?,
                        r.get::<_, bool>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
        })
        .unwrap()
    };
    assert_eq!(code(), (true, false, ">=0.1 <0.2".into()));
    earn(&db);
    world(&f.root);
    let before = badges(&db);
    assert_eq!(before.len(), 2);
    assert!(before.values().all(|(_, tier)| *tier == 3), "{before:?}");
    db.write_sql(|tx| tx.execute("UPDATE pack_pins SET code_allowed=1 WHERE pack='plan'", []))
        .unwrap();
    for file in [
        "pack.yaml",
        "questions/replies.yaml",
        "fixtures/settle.yaml",
    ] {
        edit(&src, file, "plan/replies-v1", "plan/replies-v2");
    }
    ok(add(&f.root, &src));
    assert_ne!(pin(&db, "plan"), hash);
    assert!(!code().1);
    let after = badges(&db);
    assert_eq!(after.len(), 2);
    assert_eq!(
        after["plan/lands_within-v1"],
        before["plan/lands_within-v1"]
    );
    assert_ne!(after["plan/replies-v2"].0, before["plan/replies-v1"].0);
    assert_eq!(after["plan/replies-v2"].1, 2);
    let view = world(&f.root);
    assert!(
        view["packs"]["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "plan"
                && p["tier"] == 2
                && p["detail"].as_str().unwrap().contains("code off"))
    );
    edit(&src, "pack.yaml", ">=0.1 <0.2", ">=72");
    assert!(!add(&f.root, &src).status.success());
    assert_eq!(badges(&db), after);
    assert!(
        server::wire::world(&db)
            .unwrap()
            .schema
            .questions
            .contains_key(&"plan/replies-v2".into())
    );
}

#[test]
fn a_changed_form_also_rekeys_the_other_pack_that_uses_it() {
    let f = fresh("dependent");
    let src = scratch("plan-source");
    copy(&fixture(), &src);
    ok(add(&f.root, &src));
    let report = scratch("report");
    fs::create_dir_all(report.join("questions")).unwrap();
    fs::write(
        report.join("pack.yaml"),
        "pack: report\nversion: 0.1.0\nkernel: '>=0.1 <0.2'\nuses: [plan]\n",
    )
    .unwrap();
    let q = fs::read_to_string(src.join("questions/lands_within.yaml")).unwrap();
    fs::write(
        report.join("questions/lands.yaml"),
        q.replace("plan/lands_within-v1", "report/lands-v1"),
    )
    .unwrap();
    ok(add(&f.root, &report));
    let db = Db::open(&f.root).unwrap();
    let keys = || {
        db.read_sql(|c| {
            c.prepare("SELECT template,setup FROM pack_badges")?
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect::<Result<BTreeMap<_, _>, _>>()
        })
        .unwrap()
    };
    let before = keys();
    edit(
        &src,
        "behaviours/lands.yaml",
        "form_version: \"1\"",
        "form_version: \"2\"",
    );
    ok(add(&f.root, &src));
    let after = keys();
    let changed: Vec<_> = before
        .keys()
        .filter(|k| before[*k] != after[*k])
        .map(String::as_str)
        .collect();
    assert_eq!(changed, ["plan/lands_within-v1", "report/lands-v1"]);
}
