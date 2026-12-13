//! `rehearsal export`: an encrypted archive of the data folder (design §04 "Exports",
//! §15 "Losing the one file"; package 6.3, builds 2, 8 and 10). The app lists the
//! exports it made, in `privacy_exports`, because erasure cannot reach them: they are
//! yours to delete.
//!
//! The archive is sealed with a key drawn from the folder's key, so the folder's
//! recovery phrase opens it. Inside, in order: the database (a clean copy, itself
//! encrypted with the folder's key), every blob as it is kept, and the files of
//! `kinds/` and `packs/`, `settings.toml` and `key.id`. `inbox/` is yours and not copied.
//!
//! The file: `RHEXPORT1\n`, a 19-byte nonce prefix, then chunks of at most 1 MiB, each
//! a 4-byte big-endian length and an XChaCha20-Poly1305 box whose nonce is the prefix,
//! the chunk's 4-byte number and a byte that is 1 on the last chunk only (the STREAM
//! construction), so a chunk cannot be moved, dropped or cut off unseen. The plain
//! stream is a list of entries: a 2-byte path length, the path, an 8-byte length, the
//! bytes.

use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use kernel::api::StoreError;
use kernel::nouns::Time;
use serde::Serialize;
use sha2::{Digest, Sha256};
use store::Db;
use store::key::{self, Key};
use store::rusqlite::{self, params};
use zeroize::Zeroizing;

const MAGIC: &[u8] = b"RHEXPORT1\n";
const PREFIX: usize = 19;
const CHUNK: usize = 1 << 20;

const TABLE: &str = "CREATE TABLE IF NOT EXISTS privacy_exports (
    path TEXT NOT NULL,
    made_at INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    PRIMARY KEY (path, made_at)
) STRICT;";

/// An export the app made.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Export {
    /// Where it was written.
    pub path: String,
    pub made_at: i64,
    pub bytes: u64,
    /// Whether the file is still there.
    pub here: bool,
}

/// The exports the app made, newest first, with whether each is still there.
pub fn list(db: &Db) -> Result<Vec<Export>, StoreError> {
    let rows: Vec<(String, i64, i64)> = db.read_sql(|c| {
        let have: bool = c.query_row(
            "SELECT count(*) > 0 FROM sqlite_schema WHERE name = 'privacy_exports'",
            [],
            |r| r.get(0),
        )?;
        if !have {
            return Ok(Vec::new());
        }
        let mut q = c.prepare(
            "SELECT path, made_at, bytes FROM privacy_exports ORDER BY made_at DESC, path",
        )?;
        let found = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        found.collect::<rusqlite::Result<_>>()
    })?;
    Ok(rows
        .into_iter()
        .map(|(path, made_at, bytes)| Export {
            here: Path::new(&path).is_file(),
            path,
            made_at,
            bytes: bytes as u64,
        })
        .collect())
}

/// Where an export goes when no file is named: beside the data folder, never in it.
pub fn default_path(root: &Path, now: Time) -> PathBuf {
    let name = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Rehearsal");
    let stamp = now.to_string().replace([':', 'T'], "-").replace('Z', "");
    root.parent()
        .unwrap_or(root)
        .join(format!("{name}-export-{stamp}.rhx"))
}

fn export_key(k: &Key) -> Zeroizing<[u8; 32]> {
    let mut h = Sha256::new();
    h.update(b"rehearsal export key v1\0");
    h.update(k.bytes());
    Zeroizing::new(h.finalize().into())
}

fn nonce(prefix: &[u8; PREFIX], n: u32, last: bool) -> XNonce {
    let mut out = [0u8; 24];
    out[..PREFIX].copy_from_slice(prefix);
    out[PREFIX..PREFIX + 4].copy_from_slice(&n.to_be_bytes());
    out[23] = u8::from(last);
    *XNonce::from_slice(&out)
}

/// Writes the sealed stream, a chunk at a time.
struct Sealer {
    out: BufWriter<File>,
    cipher: XChaCha20Poly1305,
    prefix: [u8; PREFIX],
    n: u32,
    buf: Zeroizing<Vec<u8>>,
    written: u64,
}

impl Sealer {
    fn new(file: File, k: &Key) -> io::Result<Sealer> {
        let mut prefix = [0u8; PREFIX];
        getrandom::fill(&mut prefix).map_err(|e| io::Error::other(e.to_string()))?;
        let mut out = BufWriter::new(file);
        out.write_all(MAGIC)?;
        out.write_all(&prefix)?;
        Ok(Sealer {
            out,
            cipher: XChaCha20Poly1305::new((&*export_key(k)).into()),
            prefix,
            n: 0,
            buf: Zeroizing::new(Vec::with_capacity(CHUNK)),
            written: (MAGIC.len() + PREFIX) as u64,
        })
    }

    fn put(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            let room = CHUNK - self.buf.len();
            let take = room.min(bytes.len());
            self.buf.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if self.buf.len() == CHUNK {
                self.flush(false)?;
            }
        }
        Ok(())
    }

    fn flush(&mut self, last: bool) -> io::Result<()> {
        let sealed = self
            .cipher
            .encrypt(&nonce(&self.prefix, self.n, last), self.buf.as_slice())
            .map_err(|_| io::Error::other("a chunk could not be sealed"))?;
        self.out.write_all(&(sealed.len() as u32).to_be_bytes())?;
        self.out.write_all(&sealed)?;
        self.written += 4 + sealed.len() as u64;
        self.n = self
            .n
            .checked_add(1)
            .ok_or_else(|| io::Error::other("the export is too large"))?;
        self.buf.clear();
        Ok(())
    }

    fn entry(&mut self, path: &str, bytes: &[u8]) -> io::Result<()> {
        let len = u16::try_from(path.len()).map_err(|_| io::Error::other("a path is too long"))?;
        self.put(&len.to_be_bytes())?;
        self.put(path.as_bytes())?;
        self.put(&(bytes.len() as u64).to_be_bytes())?;
        self.put(bytes)
    }

    fn finish(mut self) -> io::Result<u64> {
        self.flush(true)?;
        let file = self.out.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        Ok(self.written)
    }
}

/// Write an encrypted archive of the data folder to `to`, and list it. A file already at
/// `to` is not replaced.
pub fn export(db: &Db, to: &Path, now: Time) -> Result<Export, StoreError> {
    let root = db.root();
    let io = |e: io::Error| StoreError(format!("{}: {e}", to.display()));
    let k = key::find(root)
        .map_err(StoreError)?
        .ok_or_else(|| StoreError("this folder has no key yet: run `rehearsal up` first".into()))?;
    if to.starts_with(root) {
        return Err(StoreError(
            "an export goes outside the data folder, where erasure and wipe do not reach".into(),
        ));
    }
    let file = File::options()
        .write(true)
        .create_new(true)
        .open(to)
        .map_err(io)?;
    let written = (|| -> Result<u64, StoreError> {
        let mut s = Sealer::new(file, &k).map_err(io)?;

        // A clean copy of the database, encrypted with the folder's key, beside it.
        let copy = root.join(format!(".export-{}.db", std::process::id()));
        let _ = fs::remove_file(&copy);
        let target = copy
            .to_str()
            .ok_or_else(|| StoreError("the data folder's path is not UTF-8".into()))?
            .to_owned();
        db.read_sql(|c| c.execute("VACUUM INTO ?1", [&target]))?;
        let bytes = fs::read(&copy);
        let _ = fs::remove_file(&copy);
        s.entry(store::folder::DB_FILE, &bytes.map_err(io)?)
            .map_err(io)?;

        let mut files = Vec::new();
        for dir in [store::folder::BLOBS, "kinds", "packs"] {
            walk(root, &root.join(dir), &mut files).map_err(io)?;
        }
        for name in ["settings.toml", key::ID_FILE] {
            if root.join(name).is_file() {
                files.push(name.to_owned());
            }
        }
        for rel in files {
            let bytes = fs::read(root.join(&rel)).map_err(io)?;
            s.entry(&rel, &bytes).map_err(io)?;
        }
        s.finish().map_err(io)
    })();
    let written = match written {
        Ok(n) => n,
        Err(e) => {
            let _ = fs::remove_file(to);
            return Err(e);
        }
    };
    let path = to.to_string_lossy().into_owned();
    db.write_sql(|tx| {
        tx.execute_batch(TABLE)?;
        tx.execute(
            "INSERT OR REPLACE INTO privacy_exports (path, made_at, bytes) VALUES (?1, ?2, ?3)",
            params![path, now.0, written as i64],
        )
    })?;
    Ok(Export {
        path,
        made_at: now.0,
        bytes: written,
        here: true,
    })
}

fn walk(root: &Path, dir: &Path, into: &mut Vec<String>) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk(root, &path, into)?;
        } else if path.is_file() {
            let rel = path.strip_prefix(root).map_err(io::Error::other)?;
            into.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

/// Open an export with the folder's key: its entries, path and bytes, in order. A chunk
/// that was changed, moved, dropped or cut off is refused.
pub fn open(path: &Path, k: &Key) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut head = [0u8; MAGIC.len() + PREFIX];
    file.read_exact(&mut head)
        .map_err(|_| "this is not a Rehearsal export".to_owned())?;
    if &head[..MAGIC.len()] != MAGIC {
        return Err("this is not a Rehearsal export".into());
    }
    let prefix: [u8; PREFIX] = head[MAGIC.len()..].try_into().expect("prefix length");
    let cipher = XChaCha20Poly1305::new((&*export_key(k)).into());
    let mut rest = Vec::new();
    file.read_to_end(&mut rest).map_err(|e| e.to_string())?;
    let mut plain = Zeroizing::new(Vec::new());
    let (mut at, mut n) = (0usize, 0u32);
    let refused = || "the export does not open with this key, or it was changed".to_owned();
    loop {
        let len_bytes: [u8; 4] = rest
            .get(at..at + 4)
            .ok_or_else(refused)?
            .try_into()
            .expect("four bytes");
        let len = u32::from_be_bytes(len_bytes) as usize;
        let sealed = rest.get(at + 4..at + 4 + len).ok_or_else(refused)?;
        at += 4 + len;
        let last = at == rest.len();
        let chunk = cipher
            .decrypt(
                &nonce(&prefix, n, last),
                Payload {
                    msg: sealed,
                    aad: b"",
                },
            )
            .map_err(|_| refused())?;
        plain.extend_from_slice(&chunk);
        if last {
            break;
        }
        n += 1;
    }
    let mut entries = Vec::new();
    let mut i = 0usize;
    let take = |i: &mut usize, n: usize| -> Result<&[u8], String> {
        let s = plain.get(*i..*i + n).ok_or("the export is cut short")?;
        *i += n;
        Ok(s)
    };
    while i < plain.len() {
        let len = u16::from_be_bytes(take(&mut i, 2)?.try_into().expect("two bytes")) as usize;
        let name = String::from_utf8(take(&mut i, len)?.to_vec()).map_err(|e| e.to_string())?;
        let size = u64::from_be_bytes(take(&mut i, 8)?.try_into().expect("eight bytes")) as usize;
        entries.push((name, take(&mut i, size)?.to_vec()));
    }
    Ok(entries)
}
