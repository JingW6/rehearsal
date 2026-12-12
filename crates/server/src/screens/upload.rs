//! A lease is recorded before streaming any bytes. Startup, under the server
//! lock, can distinguish our abandoned uploads from other files in the inbox.
//! Keep a file lock as well, including across the blocking import.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::PathBuf;

use ingest::Ingest;
use kernel::nouns::SourceId;
use store::Db;
use store::rusqlite::params;

use super::INBOX;
use crate::{Shared, token};

fn path(db: &Db, nonce: &str) -> io::Result<PathBuf> {
    let dir = db.root().join(INBOX);
    if !dir.symlink_metadata()?.is_dir() {
        return Err(io::Error::other("expected a local inbox directory"));
    }
    Ok(dir.join(format!(".rehearsal-{nonce}.upload")))
}

fn forget(db: &Db, nonce: &str) -> io::Result<()> {
    db.write_sql(|tx| tx.execute("DELETE FROM screen_uploads WHERE nonce=?1", [nonce]))
        .map_err(|e| io::Error::other(e.0))?;
    Ok(())
}

pub(super) struct Upload {
    shared: Shared,
    nonce: String,
    pub path: PathBuf,
    pub file: File,
}

impl Upload {
    pub fn begin(shared: Shared, source: &SourceId) -> io::Result<Self> {
        let nonce = token::new()?;
        let path = path(shared.db(), &nonce)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&path)?;
        let upload = Self {
            shared,
            nonce,
            path,
            file,
        };
        upload.file.try_lock()?;
        upload
            .shared
            .db()
            .write_sql(|tx| {
                tx.execute_batch(
                    "CREATE TABLE IF NOT EXISTS screen_uploads (
                        nonce TEXT PRIMARY KEY, source TEXT NOT NULL
                    ) STRICT;",
                )?;
                tx.execute(
                    "INSERT INTO screen_uploads VALUES (?1, ?2)",
                    params![upload.nonce, source.as_str()],
                )
            })
            .map_err(|e| io::Error::other(e.0))?;
        Ok(upload)
    }

    /// A hard link publishes the complete file atomically without clobbering
    /// an earlier upload or a user's file that arrived during this import.
    pub fn publish(&self, name: &str) -> io::Result<String> {
        let (stem, ext) = name.rsplit_once('.').expect("an importer matched");
        let mut candidate = name.to_owned();
        for n in 2.. {
            match fs::hard_link(&self.path, self.path.with_file_name(&candidate)) {
                Ok(()) => return Ok(candidate),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    candidate = format!("{stem} ({n}).{ext}");
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }

    pub fn close(&mut self) -> io::Result<()> {
        if !self.nonce.is_empty() {
            fs::remove_file(&self.path)?;
            forget(self.shared.db(), &self.nonce)?;
            self.nonce.clear();
        }
        Ok(())
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        // Cancellation and ordinary errors. A failed unlink stays registered.
        let _ = self.close();
    }
}

pub(crate) fn recover(db: &Db) -> io::Result<()> {
    let leases = db
        .read_sql(|c| {
            if !c.table_exists(None, "screen_uploads")? {
                return Ok(Vec::new());
            }
            c.prepare("SELECT nonce,source FROM screen_uploads")?
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .collect()
        })
        .map_err(|e| io::Error::other(e.0))?;
    for (nonce, source) in leases {
        if nonce.len() != 64 || !nonce.bytes().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let path = path(db, &nonce)?;
        match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                forget(db, &nonce)?;
                continue;
            }
            Ok(m) if !m.is_file() => continue,
            Err(e) => return Err(e),
            _ => {}
        }
        let file = File::open(&path)?;
        match file.try_lock() {
            Err(TryLockError::WouldBlock) => continue,
            Err(TryLockError::Error(e)) => return Err(e),
            Ok(()) => {}
        }
        Ingest::open(db)
            .and_then(|ingest| ingest.resume_upload(&SourceId::new(source), &path))
            .map_err(|e| io::Error::other(e.to_string()))?;
        fs::remove_file(&path)?;
        forget(db, &nonce)?;
    }
    Ok(())
}
