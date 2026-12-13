//! The key a data folder is encrypted with (design §04, "Where everything is kept";
//! package 6.3, build 1). The database and its snapshots are SQLCipher files keyed with
//! it; each blob is sealed with a key derived from it.
//!
//! The store never makes a key and never asks the system keychain itself. It looks for a
//! folder's key in this order, and remembers what it found for the rest of the process:
//!
//! 1. a key handed to it for that folder with [`unlock`];
//! 2. with `$REHEARSAL_KEYCHAIN` set, the key file named by the folder's id in that
//!    folder, for a machine with no keychain and for tests;
//! 3. the lookup the binary installs with [`set_lookup`], which asks the system keychain
//!    (the privacy crate).
//!
//! A folder's id is in `key.id`, beside the database. It holds no secret: it names the
//! keychain item, so the folder can be moved and keep its key.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use zeroize::Zeroizing;

/// The file beside the database that names the folder's key.
pub const ID_FILE: &str = "key.id";

/// The environment variable that keeps keys in files in a folder instead of the system
/// keychain.
pub const KEYCHAIN_ENV: &str = "REHEARSAL_KEYCHAIN";

/// A data folder's key: 32 random bytes. It is wiped from memory when dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(Zeroizing<[u8; 32]>);

impl Key {
    pub fn from_bytes(bytes: [u8; 32]) -> Key {
        Key(Zeroizing::new(bytes))
    }

    /// A new key from the operating system's random source.
    pub fn generate() -> io::Result<Key> {
        let mut bytes = Zeroizing::new([0u8; 32]);
        getrandom::fill(bytes.as_mut()).map_err(|e| io::Error::other(e.to_string()))?;
        Ok(Key(bytes))
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// The key as 64 hexadecimal digits.
    pub fn hex(&self) -> Zeroizing<String> {
        Zeroizing::new(crate::copies::hex(self.bytes()))
    }

    /// A key written as 64 hexadecimal digits.
    pub fn from_hex(text: &str) -> Option<Key> {
        let text = text.trim();
        if text.len() != 64 {
            return None;
        }
        let mut bytes = Zeroizing::new([0u8; 32]);
        for (i, pair) in text.as_bytes().chunks(2).enumerate() {
            let digits = std::str::from_utf8(pair).ok()?;
            bytes[i] = u8::from_str_radix(digits, 16).ok()?;
        }
        Some(Key(bytes))
    }

    /// The SQLCipher form: a raw key, so no passphrase derivation runs at each open.
    pub(crate) fn sqlcipher(&self) -> Zeroizing<String> {
        Zeroizing::new(format!("x'{}'", self.hex().as_str()))
    }

    /// The key blobs are sealed with, derived from this one.
    pub(crate) fn blobs(&self) -> Zeroizing<[u8; 32]> {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(b"rehearsal blob key v1\0");
        h.update(self.bytes());
        Zeroizing::new(h.finalize().into())
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(..)")
    }
}

/// Where the binary looks for a folder's key when none was unlocked and no key folder is
/// set: the system keychain. It gets the folder's id.
pub type Lookup = fn(&str) -> Result<Option<Key>, String>;

static LOOKUP: OnceLock<Lookup> = OnceLock::new();

fn held() -> &'static Mutex<HashMap<PathBuf, Key>> {
    static HELD: OnceLock<Mutex<HashMap<PathBuf, Key>>> = OnceLock::new();
    HELD.get_or_init(Default::default)
}

/// The folder as a key in the map: its canonical path, so `/tmp` and `/private/tmp` are
/// one folder.
fn name(root: &Path) -> PathBuf {
    fs::canonicalize(root).unwrap_or_else(|_| std::path::absolute(root).unwrap_or(root.into()))
}

/// Install the system keychain's lookup, once, at the binary's start.
pub fn set_lookup(lookup: Lookup) {
    let _ = LOOKUP.set(lookup);
}

/// Hand the store a folder's key for the rest of this process.
pub fn unlock(root: &Path, key: Key) {
    held()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(name(root), key);
}

/// Forget a folder's key in this process (after a wipe, or in a test).
pub fn lock(root: &Path) {
    held()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&name(root));
}

/// The folder's key, if one is to be found. An error is a keychain that could not be
/// asked; no key is `Ok(None)`.
pub fn find(root: &Path) -> Result<Option<Key>, String> {
    let at = name(root);
    if let Some(key) = held().lock().unwrap_or_else(|p| p.into_inner()).get(&at) {
        return Ok(Some(key.clone()));
    }
    let Some(id) = folder_id(root).map_err(|e| format!("{}: {e}", root.join(ID_FILE).display()))?
    else {
        return Ok(None);
    };
    let found = match keychain_folder() {
        Some(dir) => file::read(&dir, &id).map_err(|e| format!("{}: {e}", dir.display()))?,
        None => match LOOKUP.get() {
            Some(lookup) => lookup(&id)?,
            None => None,
        },
    };
    if let Some(key) = &found {
        unlock(root, key.clone());
    }
    Ok(found)
}

/// The folder `$REHEARSAL_KEYCHAIN` names, if it is set.
pub fn keychain_folder() -> Option<PathBuf> {
    std::env::var_os(KEYCHAIN_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The folder's id, from `key.id`, if it has one.
pub fn folder_id(root: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(root.join(ID_FILE)) {
        Ok(text) => {
            let id = text.trim();
            if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
                Ok(Some(id.to_owned()))
            } else {
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "the folder's key id is not 32 hexadecimal digits",
                ))
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Give the folder an id, if it has none, and return it. Readable only by you.
pub fn make_folder_id(root: &Path) -> io::Result<String> {
    if let Some(id) = folder_id(root)? {
        return Ok(id);
    }
    fs::create_dir_all(root)?;
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    let id = crate::copies::hex(&bytes);
    write_private(&root.join(ID_FILE), format!("{id}\n").as_bytes())?;
    Ok(id)
}

/// Write a file only you can read, whole or not at all.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let partial = dir.join(format!(
        ".{}.partial",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _ = fs::remove_file(&partial);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&partial)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(&partial, path)
}

/// Keys kept as files in a folder of their own, one per data folder, named by its id:
/// `$REHEARSAL_KEYCHAIN/<id>.key`, readable only by you.
pub mod file {
    use super::*;

    fn path(dir: &Path, id: &str) -> PathBuf {
        dir.join(format!("{id}.key"))
    }

    pub fn read(dir: &Path, id: &str) -> io::Result<Option<Key>> {
        match fs::read_to_string(path(dir, id)) {
            Ok(text) => Key::from_hex(&Zeroizing::new(text))
                .map(Some)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a key")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn write(dir: &Path, id: &str, key: &Key) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        write_private(&path(dir, id), key.hex().as_bytes())
    }

    pub fn delete(dir: &Path, id: &str) -> io::Result<()> {
        match fs::remove_file(path(dir, id)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}
