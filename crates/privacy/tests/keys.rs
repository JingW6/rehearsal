//! Package 6.3, builds 1 and 9: the key is kept in the keychain, and shown once as a
//! recovery phrase when it is made. `prepare` is what `rehearsal up` runs, holding the
//! folder lock, before a server starts: it gives a folder its key, encrypts what was
//! written before encryption, and hands back the phrase to show, once. A folder whose key
//! is gone opens again only with the phrase.
//!
//! These tests keep keys as files: cargo sets `$REHEARSAL_KEYCHAIN` for everything it runs
//! here (`.cargo/config.toml`), so no test touches this computer's keychain.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use kernel::api::{LogId, Row, Store};
use kernel::nouns::{Event, Time, Value};
use privacy::keys::{self, Prepared};
use store::Db;
use store::key::{self, Key};

fn keychain() -> PathBuf {
    key::keychain_folder()
        .expect("run under cargo, which sets REHEARSAL_KEYCHAIN (.cargo/config.toml)")
}

fn folder(name: &str) -> PathBuf {
    keychain();
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("privacy-keys")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn key_file(root: &Path) -> PathBuf {
    let id = key::folder_id(root).unwrap().expect("the folder has an id");
    keychain().join(format!("{id}.key"))
}

fn a_note(words: &str) -> Event {
    let mut fields = std::collections::BTreeMap::new();
    fields.insert("body_text".into(), Value::Text(words.into()));
    let at = Time::parse("2026-12-01T09:00:00Z").unwrap();
    let mut e = Event::draft("message", at, vec![], fields);
    e.recorded_at = at;
    e.id = kernel::nouns::EventId::new(format!("e-{}", words.len()));
    e
}

#[test]
fn a_phrase_is_24_words_and_gives_the_key_back() {
    let k = Key::generate().unwrap();
    let phrase = keys::phrase(&k);
    assert_eq!(phrase.split_whitespace().count(), 24, "{}", phrase.as_str());
    assert_eq!(keys::from_phrase(&phrase).unwrap(), k);
    // Spacing and case are forgiven; a changed word is not.
    let shouted = phrase.to_uppercase().replace(' ', "   ");
    assert_eq!(keys::from_phrase(&shouted).unwrap(), k);
    let mut words: Vec<&str> = phrase.split_whitespace().collect();
    words.swap(0, 1);
    if words[0] != words[1] {
        assert!(
            keys::from_phrase(&words.join(" ")).is_err(),
            "a checksum catches a swap"
        );
    }
    assert!(keys::from_phrase("not a phrase").is_err());
}

#[test]
fn a_new_folder_gets_a_key_and_its_phrase_is_shown_once() {
    let root = folder("new");
    let first = keys::prepare(&root, true).unwrap();
    let Prepared::Show { phrase, .. } = first else {
        panic!("the key was made now, so its phrase is shown: {first:?}");
    };
    assert!(key_file(&root).is_file(), "the key is kept in the keychain");
    let kept = fs::read_to_string(key_file(&root)).unwrap();
    assert_eq!(
        Key::from_hex(&kept).unwrap(),
        keys::from_phrase(&phrase).unwrap()
    );
    let id = fs::read_to_string(root.join("key.id")).unwrap();
    assert!(!id.contains(kept.trim()), "the folder holds no secret");

    assert!(
        matches!(keys::prepare(&root, true).unwrap(), Prepared::Ready { .. }),
        "shown once"
    );
    // The folder the server then makes is encrypted.
    let db = Db::create(&root).unwrap();
    assert!(db.encrypted().unwrap());
    db.append(
        LogId::Observed,
        Time::parse("2026-12-01T09:00:00Z").unwrap(),
        &[Row::Event(a_note("the juniper hedge"))],
        None,
    )
    .unwrap();
    let bytes = fs::read(db.db_path()).unwrap();
    assert!(!bytes.windows(13).any(|w| w == b"juniper hedge"));
}

#[test]
fn with_no_terminal_the_phrase_waits_for_one() {
    let root = folder("no-terminal");
    assert!(matches!(
        keys::prepare(&root, false).unwrap(),
        Prepared::Waiting { .. }
    ));
    assert!(
        keys::phrase_waiting(&root),
        "the folder says a phrase is waiting"
    );
    assert!(matches!(
        keys::prepare(&root, false).unwrap(),
        Prepared::Waiting { .. }
    ));
    let Prepared::Show { phrase, .. } = keys::prepare(&root, true).unwrap() else {
        panic!("the first terminal shows it");
    };
    assert_eq!(phrase.split_whitespace().count(), 24);
    assert!(!keys::phrase_waiting(&root));
    assert!(matches!(
        keys::prepare(&root, true).unwrap(),
        Prepared::Ready { .. }
    ));
}

#[test]
fn a_folder_written_before_encryption_is_encrypted_with_a_new_key() {
    let root = folder("plain");
    let db = Db::create(&root).unwrap();
    assert!(!db.encrypted().unwrap(), "made with no key");
    db.append(
        LogId::Observed,
        Time::parse("2026-12-01T09:00:00Z").unwrap(),
        &[Row::Event(a_note("the juniper hedge"))],
        None,
    )
    .unwrap();
    db.snapshot(Time::parse("2026-12-01T10:00:00Z").unwrap())
        .unwrap();
    drop(db);

    let Prepared::Show { encrypted, .. } = keys::prepare(&root, true).unwrap() else {
        panic!("a key was made");
    };
    assert_eq!((encrypted.database, encrypted.snapshots), (true, 1));
    let db = Db::open(&root).unwrap();
    assert!(db.encrypted().unwrap());
    assert!(
        !fs::read(db.db_path())
            .unwrap()
            .windows(13)
            .any(|w| w == b"juniper hedge")
    );
}

#[test]
fn a_folder_whose_key_is_gone_opens_again_only_with_its_phrase() {
    let root = folder("lost");
    let Prepared::Show { phrase, .. } = keys::prepare(&root, true).unwrap() else {
        panic!("a key was made");
    };
    drop(Db::create(&root).unwrap());
    fs::remove_file(key_file(&root)).unwrap();
    key::lock(&root);

    match keys::prepare(&root, true) {
        Err(keys::PrepareError::Locked) => {}
        other => panic!("a folder with no key is locked, not given a new key: {other:?}"),
    }
    assert!(
        !key_file(&root).exists(),
        "no new key was made over the data"
    );

    let other = keys::phrase(&Key::generate().unwrap());
    assert!(
        keys::restore(&root, &other).is_err(),
        "another folder's phrase"
    );
    assert!(!key_file(&root).exists());

    keys::restore(&root, &phrase).unwrap();
    assert!(key_file(&root).is_file());
    assert!(matches!(
        keys::prepare(&root, true).unwrap(),
        Prepared::Ready { .. }
    ));
    assert!(Db::open(&root).is_ok());
}
