//! Package 6.3, build 1: encryption at rest (design §04 "Where everything is kept"). With
//! a key, the database and its snapshots are SQLCipher files and each blob is sealed on
//! its own, so no text is on disk in the clear. A folder with no key for it does not
//! open. A folder written before encryption is encrypted in place, keeping its content.
//!
//! The key itself, the keychain and the recovery phrase are the privacy crate's; here a
//! key is handed to the store for one folder with `store::key::unlock`.

mod support;

use std::fs;
use std::path::Path;

use kernel::api::{Cut, LogId, Row, Store};
use kernel::nouns::{EntityId, EventId};
use store::key::{self, Key};
use store::{Db, OpenError, Target};
use support::*;

const IRIS: &str = "people/iris-vandermeer";
/// Words that appear only in the content stored here.
const MARKS: [&str; 3] = ["periwinkle", "vandermeer", "tamarind orchard"];

fn everything() -> Cut {
    Cut {
        recorded_at: t("2100-01-01T00:00:00Z"),
    }
}

fn a_key(seed: u8) -> Key {
    Key::from_bytes([seed; 32])
}

fn clear_text_in(bytes: &[u8]) -> Vec<&'static str> {
    MARKS
        .into_iter()
        .filter(|m| contains(bytes, m.as_bytes()))
        .collect()
}

/// Every file under the folder whose bytes hold a mark in the clear.
fn files_in_the_clear(root: &Path) -> Vec<(String, Vec<&'static str>)> {
    files(root)
        .into_iter()
        .filter_map(|(path, bytes)| {
            let found = clear_text_in(&bytes);
            (!found.is_empty()).then(|| (path.display().to_string(), found))
        })
        .collect()
}

fn fill(db: &Db) -> EventId {
    let at = t("2026-04-01T09:00:00Z");
    let id = EventId::new("e-orchard");
    append_event(
        db,
        LogId::Observed,
        &note(
            id.as_str(),
            at,
            &[IRIS],
            "Iris Vandermeer asked about the periwinkle beds by the tamarind orchard",
        ),
    );
    db.attach(
        &id,
        b"an attachment that names the tamarind orchard and periwinkle",
    )
    .unwrap();
    db.snapshot(t("2026-04-01T10:00:00Z")).unwrap();
    id
}

#[test]
fn a_folder_with_a_key_keeps_no_text_in_the_clear() {
    let root = scratch("keyed");
    key::unlock(&root, a_key(7));
    let db = Db::create(&root).unwrap();
    let id = fill(&db);

    assert!(
        db.encrypted().unwrap(),
        "a folder made with a key is encrypted"
    );
    let header = fs::read(db.db_path()).unwrap();
    assert!(
        !header.starts_with(b"SQLite format 3"),
        "no plain SQLite header"
    );
    assert_eq!(files_in_the_clear(&root), Vec::new());

    // It still reads back, with the key.
    let read = db.read(LogId::Observed, &everything()).unwrap();
    assert_eq!(read.rows.len(), 1);
    let hash = db
        .read_sql(|c| {
            c.query_row("SELECT blob FROM attachments", [], |r| {
                r.get::<_, String>(0)
            })
        })
        .unwrap();
    assert_eq!(
        db.blob(&hash).unwrap().as_deref(),
        Some(&b"an attachment that names the tamarind orchard and periwinkle"[..]),
        "a sealed blob opens to its bytes"
    );
    // A blob is named by the hash of what it holds, not of its sealed bytes.
    let sealed = fs::read(root.join("blobs").join(&hash)).unwrap();
    assert_ne!(store::sha256_hex(&sealed), hash);
    assert_eq!(
        store::sha256_hex(b"an attachment that names the tamarind orchard and periwinkle"),
        hash
    );
    let snapshot = &db.snapshots().unwrap()[0];
    let copy = db.open_copy(snapshot).unwrap();
    let words: String = copy
        .query_row(
            "SELECT fields FROM observed WHERE id = ?1",
            [id.as_str()],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        words.contains("periwinkle"),
        "the snapshot reads with the key"
    );
    drop(copy);
    drop(db);

    // A second opening of the folder in this process uses the same key.
    let db = Db::open(&root).unwrap();
    assert_eq!(
        db.read(LogId::Observed, &everything()).unwrap().rows.len(),
        1
    );
}

#[test]
fn an_encrypted_folder_does_not_open_without_its_key() {
    let root = scratch("locked");
    key::unlock(&root, a_key(9));
    let db = Db::create(&root).unwrap();
    fill(&db);
    drop(db);

    key::lock(&root);
    match Db::open(&root) {
        Err(OpenError::Locked(at)) => assert_eq!(at, root),
        Err(e) => panic!("expected a locked folder, got {e}"),
        Ok(_) => panic!("an encrypted folder opened with no key"),
    }
    let said = OpenError::Locked(root.clone()).to_string();
    assert!(said.contains("recovery phrase"), "{said}");

    key::unlock(&root, a_key(10));
    assert!(
        matches!(Db::open(&root), Err(OpenError::Locked(_))),
        "a wrong key does not open it either"
    );
    key::unlock(&root, a_key(9));
    assert!(Db::open(&root).is_ok());
}

#[test]
fn a_folder_written_before_encryption_is_encrypted_in_place() {
    let root = scratch("in-place");
    let db = Db::create(&root).unwrap();
    let id = fill(&db);
    let before = db.read(LogId::Observed, &everything()).unwrap();
    drop(db);
    assert!(
        !files_in_the_clear(&root).is_empty(),
        "with no key, the folder is plain to begin with"
    );

    let made = store::encrypt_in_place(&root, &a_key(11)).unwrap();
    assert_eq!((made.database, made.snapshots, made.blobs), (true, 1, 1));
    assert_eq!(files_in_the_clear(&root), Vec::new());
    let leftovers: Vec<_> = files(&root)
        .into_keys()
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            name.contains("partial") || name.contains("plain") || name.ends_with("-journal")
        })
        .collect();
    assert_eq!(
        leftovers,
        Vec::<std::path::PathBuf>::new(),
        "no working copy is left"
    );

    key::unlock(&root, a_key(11));
    let db = Db::open(&root).unwrap();
    assert!(db.encrypted().unwrap());
    assert_eq!(db.read(LogId::Observed, &everything()).unwrap(), before);
    let hash = db
        .read_sql(|c| {
            c.query_row("SELECT blob FROM attachments", [], |r| {
                r.get::<_, String>(0)
            })
        })
        .unwrap();
    assert!(
        db.blob(&hash)
            .unwrap()
            .unwrap()
            .starts_with(b"an attachment")
    );
    drop(db);

    let again = store::encrypt_in_place(&root, &a_key(11)).unwrap();
    assert_eq!(
        (again.database, again.snapshots, again.blobs),
        (false, 0, 0),
        "a second run finds nothing to do"
    );
    let db = Db::open(&root).unwrap();
    let mut seen = db.read(LogId::Observed, &everything()).unwrap().rows;
    let Some(Row::Event(last)) = seen.pop() else {
        panic!("the record is still there");
    };
    assert_eq!(last.id, id);
}

#[test]
fn erasure_rewrites_encrypted_snapshots() {
    let root = scratch("erase-keyed");
    key::unlock(&root, a_key(13));
    let db = Db::create(&root).unwrap();
    db.put_kind(&person_kind(), t("2026-04-01T08:00:00Z"))
        .unwrap();
    db.put_entity(
        &person(IRIS, "iris@example.invalid"),
        t("2026-04-01T08:00:00Z"),
    )
    .unwrap();
    fill(&db);

    let erased = db.erase(&Target::Entity(EntityId::new(IRIS))).unwrap();
    assert_eq!((erased.records, erased.snapshots, erased.blobs), (1, 1, 1));
    for path in std::iter::once(db.db_path()).chain(db.snapshots().unwrap()) {
        let copy = db.open_copy(&path).unwrap();
        let mut q = copy
            .prepare("SELECT fields || entities FROM observed")
            .unwrap();
        let text: Vec<String> = q
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for row in &text {
            assert!(
                clear_text_in(row.as_bytes()).is_empty(),
                "{}: {row}",
                path.display()
            );
        }
    }
    assert!(fs::read_dir(root.join("blobs")).unwrap().next().is_none());
}

#[test]
fn a_row_store_without_a_key_still_works_as_before() {
    let db = fresh("plain");
    assert!(!db.encrypted().unwrap());
    let rows = vec![Row::Event(note(
        "e-1",
        t("2026-04-01T09:00:00Z"),
        &[IRIS],
        "plain words",
    ))];
    db.append(LogId::Observed, t("2026-04-01T09:00:00Z"), &rows, None)
        .unwrap();
    assert!(contains(&fs::read(db.db_path()).unwrap(), b"plain words"));
}
