//! The money pack's data folder and file adds, shared by its server tests and the
//! browser harness.

use std::fs;
use std::path::{Path, PathBuf};

use kernel::nouns::{Entity, EntityId, KindId, Value};
use server::{ServerFile, wire};
use store::Db;

use crate::support::{folder, send_json, t};

pub fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/money")
}

const STATED: &str = "2026-01-01T09:00:00Z";

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

fn entity(id: &str, kind: &str, keys: &[(&str, &str)], stated: &[(&str, &str)]) -> Entity {
    Entity {
        id: EntityId::new(id),
        kind: KindId::new(kind),
        keys: keys
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        stated: stated
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Value::Text((*v).to_owned())))
            .collect(),
    }
}

/// A data folder with the money pack in `packs/`, its kinds, an invented account keyed
/// by the number its bank writes, and an invented power contract keyed by the id its
/// provider writes.
pub fn money_folder(name: &str) -> PathBuf {
    let root = folder(name);
    copy_dir(&dir(), &root.join("packs/money"));
    let db = Db::open(&root).unwrap();
    let loaded = wire::packs(&root).expect("the money pack loads");
    let at = t(STATED);
    for pack in &loaded {
        for kind in pack.schema.kinds.values() {
            db.put_kind(kind, at).unwrap();
        }
    }
    for e in [
        entity(
            "00004217",
            "money/account",
            &[("account", "00004217"), ("name", "Everyday account")],
            &[("floor", "6000.00")],
        ),
        entity(
            "INV-POWER-7",
            "money/contract",
            &[("payee", "INVENTED POWER CO"), ("name", "Power tariff")],
            &[],
        ),
    ] {
        db.put_entity(&e, at).unwrap();
    }
    root
}

pub fn statement(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/money")
        .join(name)
}

/// `POST /add` of one file through one of the pack's layouts.
pub fn add(file: &ServerFile, path: &Path, layout: &str, source: &str) -> serde_json::Value {
    let (code, body) = send_json(
        file,
        "POST",
        "/add",
        &serde_json::json!({
            "path": path, "format": layout, "source": source,
            "me": ["sam@example.invalid"],
        }),
    );
    assert_eq!(code, 200, "{body}");
    body
}
