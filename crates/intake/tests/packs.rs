//! #36. No code loader is involved in installing a component declaration.
use intake::{
    Intake, Profile,
    packs::{self, Folder},
};
use kernel::{nouns::Time, schema::load_pack};
use std::{fs, path::Path};
use store::Db;

#[test]
fn listed_components_stay_off_and_bad_upload_paths_never_escape() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let mut folder = Folder::new(&db).unwrap();
    assert!(folder.put("../outside", b"no").is_err());
    assert!(folder.put("/absolute", b"no").is_err());
    assert!(folder.put("code/../../outside", b"no").is_err());
    folder.put("pack.yaml", b"pack: component\nversion: 1.0.0\nkernel: '>=1.0 <2.0'\ncode:\n  - {name: test, hash: invented}\n").unwrap();
    folder
        .put("kinds/batch.yaml", b"kind: component/batch\nversion: 1\n")
        .unwrap();
    folder
        .put(
            "questions/ready.yaml",
            br#"question: component/ready-v1
about: component/batch
answer: {outcomes: ["yes", "no"]}
horizon: 1d
observer: component/test
controlled_by: others
"#,
        )
        .unwrap();
    folder.put("code/test.wasm", b"\0invented").unwrap();
    packs::add(&db, folder, &[]).unwrap();
    let pack = load_pack(&dir.path().join("packs/component"), &[]).unwrap();
    assert!(pack.manifest.code.unwrap().contains("invented"));
    let summary = packs::list(&db, &pack.schema).unwrap();
    assert!(summary[0].detail.ends_with("code off"));
    assert_eq!(summary[0].tier, 1);
}

#[test]
fn an_archived_entity_is_still_readable_and_cannot_be_edited() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/people");
    let folder = Folder::copy(&db, &src).unwrap();
    packs::add(&db, folder, &[]).unwrap();
    let schema = load_pack(&dir.path().join("packs/people"), &[])
        .unwrap()
        .schema;
    let mut i = Intake::open(&db, schema.clone(), Time(1)).unwrap();
    let mut profile: Profile = serde_json::from_value(
        serde_json::json!({"name":"Echo","entity":{"id":"echo","kind":"people/person"}}),
    )
    .unwrap();
    i.save_profile(profile.clone()).unwrap();
    db.archive_pack("people", Time(2)).unwrap();
    let mut i = Intake::open(&db, schema.clone(), Time(3)).unwrap();
    assert_eq!(i.profiles["echo"], profile);
    profile.name = "Edited".into();
    assert!(i.save_profile(profile).is_err());
    assert_eq!(
        Intake::open(&db, schema, Time(4)).unwrap().profiles["echo"].name,
        "Echo"
    );
}

#[test]
fn failed_pin_write_restores_the_previous_folder() {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    let install = |version: &str| {
        let mut folder = Folder::new(&db).unwrap();
        folder
            .put(
                "pack.yaml",
                format!("pack: demo\nversion: {version}\nkernel: '>=1.0 <2.0'\n").as_bytes(),
            )
            .unwrap();
        packs::add(&db, folder, &[])
    };
    let (_, hash) = install("0.1.0").unwrap();
    db.write_sql(|tx|tx.execute_batch("CREATE TRIGGER fail_pin BEFORE UPDATE ON pack_pins BEGIN SELECT raise(ABORT,'fixture'); END;")).unwrap();
    assert!(
        install("0.2.0")
            .unwrap_err()
            .to_string()
            .contains("fixture")
    );
    assert_eq!(
        Folder::copy(&db, &dir.path().join("packs/demo"))
            .unwrap()
            .hash(),
        hash
    );
    assert_eq!(fs::read_dir(dir.path().join("packs")).unwrap().count(), 1);
}
