//! The five "Done when" sentences of package 1.2, one test each.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use kernel::api::{Source, observe};
use kernel::nouns::{SourceId, Value};
use kernel::schema::fixtures::load_fixtures;
use sha2::{Digest, Sha256};
use sources::files::{FileSource, Format, envelope, pack_mappings, start};
use support::*;

/// 1. Each fixture file read twice gives identical events and content keys.
#[test]
fn each_fixture_file_read_twice_gives_identical_events_and_content_keys() {
    for case in every_fixture() {
        let first = case.source().import().unwrap_or_else(|r| panic!("{r}"));
        let second = case.source().import().unwrap_or_else(|r| panic!("{r}"));
        assert!(!first.events.is_empty(), "{}: no events", case.name);
        assert_eq!(
            first.events, second.events,
            "{}: the events differ",
            case.name
        );
        let keys = |i: &sources::files::Import| -> Vec<String> {
            i.events
                .iter()
                .map(|e| e.content_key.clone().expect("a key"))
                .collect()
        };
        assert_eq!(
            keys(&first),
            keys(&second),
            "{}: the keys differ",
            case.name
        );

        // Read again page by page through the Source trait: the same events, in order.
        let source = case.source().with_page_size(2);
        let mut cursor = start(source.id());
        let mut paged = Vec::new();
        loop {
            let page = source.read(&cursor).unwrap();
            let done = page.events.is_empty();
            paged.extend(page.events);
            cursor = page.next;
            if done {
                break;
            }
        }
        assert_eq!(paged, first.events, "{}: paged reading differs", case.name);
    }
}

/// 2. The same message in two export formats gets the same content key.
#[test]
fn the_same_message_in_two_export_formats_gets_the_same_content_key() {
    // A mail exported by a mail program (quoted-printable, UTC), by Gmail's Takeout
    // (base64, CRLF, +0100, the sender's address in capitals) and by Outlook.
    let id = "<m1.ada@example.org>";
    let key_of = |name: &str| -> String {
        let events = events(name);
        let e = events
            .iter()
            .find(|e| json(e, "seen_via")[0]["native_id"] == id)
            .unwrap_or_else(|| panic!("{name} has no {id}"));
        e.content_key.clone().unwrap()
    };
    let mbox = key_of("mbox");
    assert_eq!(mbox, key_of("takeout"), "mbox and Takeout");
    assert_eq!(mbox, key_of("pst"), "mbox and Outlook");

    // A WhatsApp chat exported from iOS (seconds, day first, 24-hour clock) and from
    // Android (no seconds, month first, 12-hour clock).
    let ios = events("whatsapp-ios");
    let android = events("whatsapp-android");
    for body in [
        "Is the pump running?",
        "Not yet. I asked at nine.\nIt usually starts within the hour.",
        "Tank A is full 🎉",
    ] {
        let a = with(&ios, "body_text", body);
        let b = with(&android, "body_text", body);
        assert_eq!(a.content_key, b.content_key, "{body}");
        assert_eq!(a.id, b.id, "{body}");
    }

    // A transaction in an OFX statement and in the bank's CSV download, including the
    // second identical coffee of a day.
    let ofx = events("ofx");
    let csv = events("bank-csv");
    for (date, amount) in [("2026-12-08", "-12.50"), ("2026-12-09", "-3.50")] {
        let keys = |events: &[kernel::nouns::Event]| -> Vec<String> {
            events
                .iter()
                .filter(|e| text(e, "date") == date && text(e, "amount") == amount)
                .map(|e| e.content_key.clone().unwrap())
                .collect()
        };
        assert!(!keys(&ofx).is_empty());
        assert_eq!(keys(&ofx), keys(&csv), "{date} {amount}");
    }
}

fn broken() -> Vec<(FileSource, Vec<(&'static str, &'static str)>)> {
    let bank = sources::files::Options {
        account: Some("00001234".into()),
        ..sam()
    };
    let case = |rel: &str, format: Format| {
        FileSource::new(SourceId::new(rel), fixture(rel), format, fetched()).with_options(sam())
    };
    vec![
        (
            case("broken/bad-date.mbox", Format::Mbox),
            vec![("message 2 (line 10)", "someday soon")],
        ),
        (
            case("broken/telegram-truncated.json", Format::Telegram),
            vec![("line ", "does not parse")],
        ),
        (
            case("broken/unclosed.ics", Format::Calendar),
            vec![
                ("event no-start@example.org", "no DTSTART"),
                ("line 15", "never closed"),
            ],
        ),
        (
            case("broken/statement.ofx", Format::Ofx),
            vec![("transaction 2026120901", "`twelve`")],
        ),
        (
            case(
                "broken/statement.csv",
                Format::Table(Box::new(bank_layout())),
            )
            .with_options(bank),
            vec![("line 6", "31/02/2026"), ("line 8", "cannot be read")],
        ),
        (
            case("broken/household.beancount", Format::Beancount),
            vec![("transaction at line 11", "does not balance")],
        ),
        (
            case("broken/whatsapp-mixed-dates.txt", Format::WhatsApp),
            vec![("lines 2 and 3", "month first")],
        ),
        (
            case("broken/note-truncated.pdf", Format::Pdf),
            vec![("the whole file", "not a PDF")],
        ),
        (
            case("broken/levels.xlsx", Format::Table(Box::new(toy_layout()))),
            vec![("the whole file", "not a spreadsheet")],
        ),
        (
            case("broken/archive-truncated.pst", Format::Pst),
            vec![("the whole file", "not an Outlook data file")],
        ),
    ]
}

/// 3. A malformed file fails with a receipt that names what was not read, and stores
///    nothing partial.
#[test]
fn a_malformed_file_fails_with_a_receipt_and_stores_nothing_partial() {
    for (source, expect) in broken() {
        let name = source.id().to_string();
        let receipt = match source.import() {
            Ok(i) => panic!("{name} was read: {}", i.receipt),
            Err(r) => r,
        };
        assert!(receipt.failed(), "{name}");
        assert!(
            receipt.to_string().contains("nothing from it was stored"),
            "{name}: {receipt}"
        );
        for (at, why) in expect {
            assert!(
                receipt
                    .not_read
                    .iter()
                    .any(|p| p.at.contains(at) && p.why.contains(why)),
                "{name}: the receipt does not name `{at}` with `{why}`:\n{receipt}"
            );
        }

        // Even one record a page, nothing reaches the store, and no cursor moves.
        let source = source.with_page_size(1);
        let store = MemStore::new();
        let cursor = start(source.id());
        let done = observe(&store, &source, &cursor, fetched());
        assert!(done.is_err(), "{name}: observe stored a page");
        assert_eq!(store.rows(), 0, "{name}");
        assert_eq!(store.cursor(source.id()), None, "{name}");
    }
}

/// Each file's bytes, length and modification time, and the names in its folder.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (String, u64, SystemTime)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::metadata(&path).unwrap();
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            let bytes = fs::read(&path).unwrap();
            let sha = envelope::hex(&Sha256::digest(&bytes));
            out.insert(path, (sha, meta.len(), meta.modified().unwrap()));
        }
    }
    out
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn set_mode(dir: &Path, file: u32, folder: u32) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            set_mode(&path, file, folder);
            fs::set_permissions(&path, fs::Permissions::from_mode(folder)).unwrap();
        } else {
            fs::set_permissions(&path, fs::Permissions::from_mode(file)).unwrap();
        }
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(folder)).unwrap();
}

/// 4. No importer writes to its source.
#[test]
fn no_importer_writes_to_its_source() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-writes");
    if root.exists() {
        set_mode(&root, 0o644, 0o755);
        fs::remove_dir_all(&root).unwrap();
    }
    copy_tree(&fixture(""), &root.join("fixtures"));
    copy_tree(&toy_dir().join("fixtures"), &root.join("toy"));
    let moved = |p: &Path| -> PathBuf {
        if let Ok(rest) = p.strip_prefix(fixture("")) {
            return root.join("fixtures").join(rest);
        }
        root.join("toy")
            .join(p.strip_prefix(toy_dir().join("fixtures")).unwrap())
    };
    let read_all = |label: &str| {
        for case in every_fixture() {
            let source = FileSource::new(
                SourceId::new(case.name),
                moved(&case.path),
                case.format.clone(),
                fetched(),
            )
            .with_options(case.options.clone())
            .with_page_size(3);
            source.import().unwrap_or_else(|r| panic!("{label}: {r}"));
            let mut cursor = start(source.id());
            loop {
                let page = source
                    .read(&cursor)
                    .unwrap_or_else(|e| panic!("{label}: {e}"));
                cursor = page.next;
                if page.events.is_empty() {
                    break;
                }
            }
        }
        for (source, _) in broken() {
            let path = moved(&fixture(&source.id().to_string()));
            let moved = FileSource::new(
                source.id().clone(),
                path,
                source.format().clone(),
                fetched(),
            )
            .with_options(source.options().clone());
            assert!(moved.import().is_err(), "{label}: a broken file was read");
        }
    };

    // Writable files: nothing they hold, their times or their folders changes.
    let before = snapshot(&root);
    read_all("writable");
    assert_eq!(
        before,
        snapshot(&root),
        "a file or a folder changed while it was read"
    );

    // Read-only files in read-only folders read just as well.
    set_mode(&root, 0o444, 0o555);
    read_all("read-only");
    set_mode(&root, 0o644, 0o755);
    assert_eq!(before, snapshot(&root));
}

/// 5. The toy pack's column mapping turns its fixture CSV into the expected events.
#[test]
fn the_toy_packs_column_mapping_turns_its_fixture_csv_into_the_expected_events() {
    let pack = toy();
    let mappings = pack_mappings(&pack).unwrap_or_else(|r| panic!("{}", r.join("\n")));
    assert_eq!(mappings.len(), 1);
    let layout = mappings.into_iter().next().unwrap();
    assert_eq!(layout.source, "_toy/level_readings");

    let source = FileSource::new(
        SourceId::new("toy-logger"),
        pack.dir.join("fixtures/level_readings.csv"),
        Format::Table(Box::new(layout)),
        fetched(),
    );
    let got = source.import().unwrap_or_else(|r| panic!("{r}")).events;

    // The expected events are the level readings of the toy world's observed log.
    let world = load_fixtures(&pack).unwrap_or_else(|r| panic!("{}", r.join("\n")));
    let want: Vec<_> = world
        .events
        .iter()
        .filter(|e| e.kind.as_str() == "_toy/level")
        .collect();
    assert_eq!(got.len(), want.len());
    for (g, w) in got.iter().zip(want) {
        assert_eq!(g.kind, w.kind);
        assert_eq!(g.at, w.at);
        assert_eq!(g.entities, w.entities);
        assert_eq!(g.fields.get("litres"), w.fields.get("litres"));
        assert_eq!(g.fields.get("method"), Some(&Value::Text("export".into())));
    }

    // The same rows in a spreadsheet, read through the same mapping, are the same
    // records.
    let sheet = events("sheet");
    let keys =
        |es: &[kernel::nouns::Event]| es.iter().map(|e| e.content_key.clone()).collect::<Vec<_>>();
    assert_eq!(keys(&sheet), keys(&got));
    assert_eq!(
        sheet
            .iter()
            .map(|e| &e.fields["litres"])
            .collect::<Vec<_>>(),
        got.iter().map(|e| &e.fields["litres"]).collect::<Vec<_>>()
    );
}
