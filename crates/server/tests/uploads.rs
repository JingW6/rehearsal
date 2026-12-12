//! #64. Exit the process without unwinding a real HTTP upload. Restart from
//! disk twice so a second recovery cannot lose evidence or duplicate a record.
mod support;

use std::fs;
use std::io::Write;
use std::net::TcpStream;
use std::path::Path;
use std::process::Command;

use ingest::{Hooks, Unwired, Wire};
use kernel::api::Source;
use kernel::nouns::{Event, SourceId, Time};
use privacy::{Book, On, Rule};
use store::Db;
use support::*;

const MAIL: &[u8] = include_bytes!("fixtures/mail/first.mbox");
const SECRET: &[u8] = b"Could you both";

fn contains(root: &Path, needle: &[u8]) -> bool {
    fs::read_dir(root).unwrap().flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            contains(&path, needle)
        } else {
            fs::read(path)
                .unwrap_or_default()
                .windows(needle.len())
                .any(|w| w == needle)
        }
    })
}

fn restricted(root: &Path) {
    let db = Db::open(root).unwrap();
    let book = Book::open(&db).unwrap();
    let mail = SourceId::new("mail");
    book.add(&mail, Default::default(), Time(1)).unwrap();
    book.allow(&mail, &Rule::new(On::All, "")).unwrap();
    book.block(&mail, &Rule::new(On::Person, "dan@example.org"))
        .unwrap();
}

fn upload(file: &server::ServerFile) -> serde_json::Value {
    let (code, _, body) = exchange(file.port, "POST /drop?name=first.mbox", &good(file), MAIL);
    assert_eq!(code, 200, "{}", String::from_utf8_lossy(&body));
    serde_json::from_slice(&body).unwrap()
}

struct ExitAfterCommit;

impl Wire for ExitAfterCommit {
    fn readers(_: &Db) -> Vec<(SourceId, Box<dyn Source>)> {
        vec![]
    }
    fn hooks(_: &Db) -> Box<dyn Hooks + '_> {
        Box::new(Self)
    }
}

impl Hooks for ExitAfterCommit {
    fn open(&self, _: &Db, _: &Event, _: Time) -> Result<(), String> {
        Ok(())
    }
    fn settle(&self, db: &Db, _: Time) -> Result<(), String> {
        // The blocked message advances the final cursor. No publication yet.
        if db
            .read_sql(|c| {
                c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM cursors WHERE position LIKE 'sha256:%@2')",
                    [],
                    |r| r.get::<_, bool>(0),
                )
            })
            .unwrap()
        {
            std::process::exit(77)
        }
        Ok(())
    }
}

fn interrupted_upload(root: &Path) -> ! {
    let running = start_with(
        root,
        vec![server::screens::routes::<ExitAfterCommit>()],
        vec![],
    );
    if std::env::var_os("REHEARSAL_UPLOAD_TEST_STREAM").is_some() {
        let file = running.info();
        let mut socket = TcpStream::connect(("127.0.0.1", file.port)).unwrap();
        write!(
            socket,
            "POST /drop?name=first.mbox HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\
             Authorization: Bearer {}\r\nContent-Length: 4096\r\n\r\n",
            file.port, file.token
        )
        .unwrap();
        socket.write_all(MAIL).unwrap();
        eventually("body reached disk", || contains(root, SECRET));
        // A second start while this upload is still active must do nothing.
        assert!(matches!(
            server::bind(options(root, &clock())).unwrap(),
            server::Bind::Held
        ));
        assert!(contains(root, SECRET));
        std::process::exit(77)
    }
    upload(running.info());
    panic!("did not stop at the commit boundary");
}

#[test]
fn restart_cleans_only_abandoned_uploads_and_keeps_committed_evidence() {
    if let Some(root) = std::env::var_os("REHEARSAL_UPLOAD_TEST_ROOT") {
        interrupted_upload(Path::new(&root));
    }
    for stream in [true, false] {
        let root = folder("crash-drop");
        restricted(&root);
        let inbox = root.join("inbox");
        for name in ["first.mbox", ".tmpABCDEF", "other.part"] {
            fs::write(inbox.join(name), "someone else's file").unwrap();
        }
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "restart_cleans_only_abandoned_uploads_and_keeps_committed_evidence",
            ])
            .env("REHEARSAL_UPLOAD_TEST_ROOT", &root)
            .env_remove("REHEARSAL_UPLOAD_TEST_STREAM");
        if stream {
            child.env("REHEARSAL_UPLOAD_TEST_STREAM", "1");
        }
        assert_eq!(child.status().unwrap().code(), Some(77));
        assert!(contains(&root, SECRET));
        for _ in 0..2 {
            let running = start_with(&root, vec![server::screens::routes::<Unwired>()], vec![]);
            assert!(
                !contains(&root, SECRET),
                "stale bytes after restart, streaming = {stream}"
            );
            let db = Db::open(&root).unwrap();
            let count: i64 = db
                .read_sql(|c| c.query_row("SELECT count(*) FROM observed", [], |r| r.get(0)))
                .unwrap();
            assert_eq!(count, i64::from(!stream));
            if !stream {
                let hash: String = db
                    .read_sql(|c| {
                        c.query_row(
                            "SELECT substr(json_extract(fields, '$.raw_ref'),8) FROM observed",
                            [],
                            |r| r.get(0),
                        )
                    })
                    .unwrap();
                let bytes = db.blob(&hash).unwrap().unwrap();
                assert!(String::from_utf8(bytes).unwrap().contains("shared folder"));
            }
            running.stop();
        }
        for name in ["first.mbox", ".tmpABCDEF", "other.part"] {
            assert_eq!(fs::read(inbox.join(name)).unwrap(), b"someone else's file");
        }
        let running = start_with(&root, vec![server::screens::routes::<Unwired>()], vec![]);
        let result = upload(running.info());
        assert_eq!(result["counts"]["added"], u64::from(stream));
        if stream {
            assert_eq!(result["counts"]["blocked"], 1);
        }
        assert_eq!(result["kept"], false);
        assert!(!contains(&root, SECRET));
        assert_eq!(fs::read_dir(inbox).unwrap().count(), 3);
    }
}

// The cursor is already committed but Keep hasn't attached the allowed bytes.
// A live lock, an unregistered name and an abandoned lease coexist.
#[test]
fn startup_finishes_pending_evidence_and_respects_a_live_lease() {
    use ingest::{Ingest, NoHooks, Raw};
    use sources::files::{FileSource, Format};

    let root = folder("upload-lease");
    restricted(&root);
    let db = Db::open(&root).unwrap();
    let id = SourceId::new("mail");
    let path = |digit: &str| {
        root.join("inbox")
            .join(format!(".rehearsal-{}.upload", digit.repeat(64)))
    };
    for digit in ["a", "b", "c"] {
        fs::write(path(digit), MAIL).unwrap();
    }
    let held = fs::File::open(path("b")).unwrap();
    held.lock().unwrap();
    db.write_sql(|tx| {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS screen_uploads(
                nonce TEXT PRIMARY KEY, source TEXT NOT NULL
            ) STRICT;",
        )?;
        for digit in ["a", "b"] {
            tx.execute(
                "INSERT INTO screen_uploads VALUES (?1,'mail')",
                [digit.repeat(64)],
            )?;
        }
        Ok(())
    })
    .unwrap();
    let now = Time(123);
    let ingest = Ingest::open(&db).unwrap();
    let reader = FileSource::new(id.clone(), path("a"), Format::Mbox, now);
    let mut part = ingest.read(&id, &reader, now).unwrap();
    let hash = reader.import().unwrap().receipt.sha256;
    for record in &mut part.staged {
        record.raw = Raw::File {
            path: path("a"),
            hash: hash.clone(),
        };
    }
    let batch = ingest.batch(vec![part]).unwrap();
    let mut pending = ingest.plan(&batch).unwrap();
    while !db
        .read_sql(|c| {
            c.query_row("SELECT EXISTS(SELECT 1 FROM observed)", [], |r| {
                r.get::<_, bool>(0)
            })
        })
        .unwrap()
    {
        assert!(ingest.step(&mut pending, &NoHooks, now).unwrap());
    }
    let evidence: String = db
        .read_sql(|c| c.query_row("SELECT hash FROM ingest_keeps", [], |r| r.get(0)))
        .unwrap();
    assert!(db.blob(&evidence).unwrap().is_none());
    // A hand-off on the same source may have staged bytes of its own.
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO ingest_keeps VALUES ('other','mail','other',NULL,X'01')",
            [],
        )
    })
    .unwrap();
    for _ in 0..2 {
        start_with(&root, vec![], vec![]).stop();
        assert!(!path("a").exists());
        assert_eq!(fs::read(path("b")).unwrap(), MAIL);
        assert_eq!(fs::read(path("c")).unwrap(), MAIL);
        assert!(
            db.read_sql(|c| c.query_row(
                "SELECT EXISTS(SELECT 1 FROM ingest_keeps WHERE record='other')",
                [],
                |r| r.get::<_, bool>(0)
            ))
            .unwrap(),
            "unrelated pending write removed"
        );
        let bytes = db.blob(&evidence).unwrap().unwrap();
        let event: Event = serde_json::from_slice(&bytes).unwrap();
        assert!(
            event.fields["body_text"]
                .as_text()
                .unwrap()
                .contains("shared folder")
        );
        assert!(db.blob(&hash).unwrap().is_none());
    }
}
