//! Encryption at rest (package 6.3, build 1): SQLCipher for the database and its
//! snapshots, and a sealed envelope for each blob. A key is used only by a build with
//! SQLCipher in it (the `encryption` feature): a plain SQLite build ignores `PRAGMA key`,
//! so it is refused instead of writing a file that looks encrypted and is not.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use kernel::api::StoreError;
use rusqlite::{Connection, OpenFlags};

use crate::key::Key;
use crate::{Sql, folder, refuse};

/// The first bytes of a plain SQLite file.
const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

/// The first bytes of a sealed blob: then a 24-byte nonce, then the sealed bytes.
const SEALED: &[u8; 8] = b"RHBLOB1\n";
const NONCE: usize = 24;

/// Whether a database file is plain SQLite. An empty or missing file is not encrypted
/// either: it has no pages yet.
pub(crate) fn is_plain(path: &Path) -> io::Result<bool> {
    let mut head = [0u8; 16];
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(e) => return Err(e),
    };
    let mut read = 0;
    while read < head.len() {
        match file.read(&mut head[read..])? {
            0 => break,
            n => read += n,
        }
    }
    Ok(read == 0 || &head[..read] == &SQLITE_HEADER[..read])
}

/// Key a connection before it reads anything. Refused by a build without SQLCipher.
pub(crate) fn apply(conn: &Connection, key: &Key) -> rusqlite::Result<()> {
    conn.execute_batch(&format!("PRAGMA key = \"{}\";", key.sqlcipher().as_str()))?;
    let cipher: Option<String> = conn
        .query_row("PRAGMA cipher_version", [], |r| r.get(0))
        .ok();
    if cipher.is_none_or(|v| v.is_empty()) {
        return Err(rusqlite::Error::InvalidParameterName(
            "this build of Rehearsal has no SQLCipher, so it cannot open or write an \
             encrypted folder"
                .into(),
        ));
    }
    Ok(())
}

/// Open a database file of this folder (the live one, or a snapshot), keyed if it is
/// encrypted.
pub(crate) fn open_file(path: &Path, key: Option<&Key>) -> Result<Connection, StoreError> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .sql()?;
    if !is_plain(path).map_err(|e| StoreError(e.to_string()))? {
        let Some(key) = key else {
            return refuse(format!(
                "{} is encrypted and this folder's key was not found",
                path.display()
            ));
        };
        apply(&conn, key).sql()?;
    }
    Ok(conn)
}

/// Seal a blob's bytes. The blob's name is bound in, so a sealed file cannot be passed
/// off under another name.
pub(crate) fn seal(key: &Key, name: &str, plain: &[u8]) -> Result<Vec<u8>, StoreError> {
    let cipher = XChaCha20Poly1305::new((&*key.blobs()).into());
    let mut nonce = [0u8; NONCE];
    getrandom::fill(&mut nonce).map_err(|e| StoreError(e.to_string()))?;
    let sealed = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plain,
                aad: name.as_bytes(),
            },
        )
        .map_err(|_| StoreError("a blob could not be sealed".into()))?;
    let mut out = Vec::with_capacity(SEALED.len() + NONCE + sealed.len());
    out.extend_from_slice(SEALED);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(out)
}

pub(crate) fn is_sealed(bytes: &[u8]) -> bool {
    bytes.starts_with(SEALED)
}

/// A blob file's bytes, unsealed if they are sealed.
pub(crate) fn unseal(key: Option<&Key>, name: &str, bytes: Vec<u8>) -> Result<Vec<u8>, StoreError> {
    if !is_sealed(&bytes) {
        return Ok(bytes);
    }
    let Some(key) = key else {
        return refuse(format!(
            "blob {name} is sealed and this folder's key was not found"
        ));
    };
    if bytes.len() < SEALED.len() + NONCE {
        return refuse(format!("blob {name} is cut short"));
    }
    let (nonce, sealed) = bytes[SEALED.len()..].split_at(NONCE);
    XChaCha20Poly1305::new((&*key.blobs()).into())
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: sealed,
                aad: name.as_bytes(),
            },
        )
        .map_err(|_| StoreError(format!("blob {name} does not open with this folder's key")))
}

/// What [`encrypt_in_place`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Encrypted {
    /// The live database was plain and is now encrypted.
    pub database: bool,
    pub snapshots: usize,
    pub blobs: usize,
}

/// Encrypt a folder written before encryption, in place: the database, each snapshot and
/// each blob. What is already encrypted is left alone, so a run that stopped part way can
/// be asked for again. The caller holds the folder lock: nothing else may have the
/// database open.
pub fn encrypt_in_place(root: &Path, key: &Key) -> Result<Encrypted, StoreError> {
    let io = |e: io::Error| StoreError(e.to_string());
    let mut done = Encrypted::default();
    let mut databases = vec![(root.join(folder::DB_FILE), true)];
    if let Ok(entries) = fs::read_dir(root.join(folder::SNAPSHOTS)) {
        let mut found: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "db"))
            .collect();
        found.sort();
        databases.extend(found.into_iter().map(|p| (p, false)));
    }
    for (path, live) in databases {
        let regular = path
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_file());
        if !regular || fs::metadata(&path).map(|m| m.len()).unwrap_or(0) == 0 {
            continue;
        }
        if !is_plain(&path).map_err(io)? {
            continue;
        }
        if live {
            // A damaged database is refused as opening it would refuse it, before any
            // copy of it is made.
            let conn =
                Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).sql()?;
            let found = crate::migrate::integrity(&conn);
            if !found.is_empty() {
                return Err(StoreError(crate::OpenError::Corrupt(found).to_string()));
            }
        }
        encrypt_file(&path, key)?;
        if live {
            done.database = true;
        } else {
            done.snapshots += 1;
        }
    }
    if let Ok(entries) = fs::read_dir(root.join(folder::BLOBS)) {
        for entry in entries {
            let path = entry.map_err(io)?.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let named = name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit());
            let regular = path
                .symlink_metadata()
                .is_ok_and(|m| m.file_type().is_file());
            if !named || !regular {
                continue;
            }
            let bytes = fs::read(&path).map_err(io)?;
            if is_sealed(&bytes) {
                continue;
            }
            let sealed = seal(key, name, &bytes)?;
            crate::key::write_private(&path, &sealed).map_err(io)?;
            done.blobs += 1;
        }
    }
    Ok(done)
}

/// Write an encrypted copy of a plain database beside it, then put it in its place.
fn encrypt_file(path: &Path, key: &Key) -> Result<(), StoreError> {
    let io = |e: io::Error| StoreError(e.to_string());
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let partial = path.with_file_name(format!(".{name}.partial"));
    let _ = fs::remove_file(&partial);
    {
        let conn = Connection::open_with_flags(
            path,
            // ATTACH opens with these flags too: it must be able to make the copy.
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .sql()?;
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .sql()?;
        let target = partial
            .to_str()
            .ok_or_else(|| StoreError("the data folder's path is not UTF-8".into()))?;
        conn.execute(
            "ATTACH DATABASE ?1 AS encrypted KEY ?2",
            rusqlite::params![target, key.sqlcipher().as_str()],
        )
        .sql()?;
        apply_check(&conn)?;
        conn.query_row("SELECT sqlcipher_export('encrypted')", [], |_| Ok(()))
            .sql()?;
        conn.execute_batch(&format!("PRAGMA encrypted.user_version = {version};"))
            .sql()?;
        conn.execute_batch("DETACH DATABASE encrypted;").sql()?;
    }
    fs::File::open(&partial)
        .and_then(|f| f.sync_all())
        .map_err(io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&partial, fs::Permissions::from_mode(0o600)).map_err(io)?;
    }
    fs::rename(&partial, path).map_err(io)?;
    for side in ["-journal", "-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(side);
        let _ = fs::remove_file(PathBuf::from(sidecar));
    }
    Ok(())
}

/// A plain SQLite build has no `sqlcipher_export`: refuse before writing anything.
fn apply_check(conn: &Connection) -> Result<(), StoreError> {
    let cipher: Option<String> = conn
        .query_row("PRAGMA cipher_version", [], |r| r.get(0))
        .ok();
    if cipher.is_none_or(|v| v.is_empty()) {
        return refuse("this build of Rehearsal has no SQLCipher, so it cannot encrypt a folder");
    }
    Ok(())
}
