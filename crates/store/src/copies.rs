//! Copies of content beside the log rows: raw files in `blobs/`, named by their hash and
//! attached to records, and embeddings in the vector table. Erasure clears both.

use std::fs;
use std::io::Write;
use std::path::Path;

use kernel::api::StoreError;
use kernel::nouns::EventId;
use rusqlite::{OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};

use crate::key::Key;
use crate::{Db, Sql, cipher, folder, refuse};

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The `seq` of an observed record that still holds its content.
fn live_record(tx: &Transaction, record: &EventId) -> Result<i64, StoreError> {
    let found: Option<(i64, bool)> = tx
        .query_row(
            "SELECT seq, erased FROM observed WHERE id = ?1",
            [record.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .sql()?;
    match found {
        None => refuse(format!("the observed log holds no record {record}")),
        Some((_, true)) => refuse(format!(
            "record {record} was erased; nothing is added to it"
        )),
        Some((seq, false)) => Ok(seq),
    }
}

impl Db {
    /// Keep a raw file or attachment of an observed record in `blobs/`, named by the
    /// hex SHA-256 of its bytes. Returns the name.
    pub fn attach(&self, record: &EventId, bytes: &[u8]) -> Result<String, StoreError> {
        let hash = hex(&Sha256::digest(bytes));
        let dir = self.root().join(folder::BLOBS);
        let path = dir.join(&hash);
        if dir.is_symlink() || path.is_symlink() {
            return refuse("a blob must be inside the data folder");
        }
        if !path.exists() {
            fs::create_dir_all(&dir).map_err(|e| StoreError(e.to_string()))?;
            let partial = dir.join(format!(".{hash}.partial"));
            // With a key, the file holds the blob sealed (package 6.3).
            let written = match self.key() {
                Some(key) => cipher::seal(key, &hash, bytes)?,
                None => bytes.to_vec(),
            };
            // Never truncate an existing inode: it could be a link to the
            // external original. A crashed writer may have left a prefix.
            if partial
                .try_exists()
                .map_err(|e| StoreError(e.to_string()))?
            {
                let regular = partial.symlink_metadata().is_ok_and(|m| m.is_file());
                let leftover = if self.key().is_some() {
                    // A sealed prefix cannot be compared: its nonce was random.
                    regular
                } else {
                    regular
                        && partial
                            .symlink_metadata()
                            .is_ok_and(|m| m.len() <= bytes.len() as u64)
                        && bytes.starts_with(
                            &fs::read(&partial).map_err(|e| StoreError(e.to_string()))?,
                        )
                };
                if !leftover {
                    return refuse("unexpected file at the blob staging path");
                }
                fs::remove_file(&partial).map_err(|e| StoreError(e.to_string()))?;
            }
            let mut file = fs::File::create_new(&partial).map_err(|e| StoreError(e.to_string()))?;
            file.write_all(&written)
                .and_then(|()| file.sync_all())
                .map_err(|e| StoreError(e.to_string()))?;
            fs::rename(&partial, &path).map_err(|e| StoreError(e.to_string()))?;
        }
        self.tx(|tx| {
            let seq = live_record(tx, record)?;
            tx.execute(
                "INSERT INTO blobs (hash, size) VALUES (?1, ?2)
                 ON CONFLICT (hash) DO UPDATE SET erased = 0",
                params![hash, bytes.len() as i64],
            )
            .sql()?;
            tx.execute(
                "INSERT OR IGNORE INTO attachments (record, blob) VALUES (?1, ?2)",
                params![seq, hash],
            )
            .sql()?;
            Ok(())
        })?;
        Ok(hash)
    }

    /// The bytes of a blob, if it is kept.
    pub fn blob(&self, hash: &str) -> Result<Option<Vec<u8>>, StoreError> {
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return refuse(format!("`{hash}` is not a blob name"));
        }
        read(self.root(), self.key(), hash)
    }

    /// Delete the files of blobs erasure marked: an erasure that stopped between its
    /// commit and the files leaves them for the next open.
    pub(crate) fn sweep_blobs(&self) -> Result<(), StoreError> {
        let gone: Vec<String> = self.read_sql(|c| {
            let mut q = c.prepare("SELECT hash FROM blobs WHERE erased = 1")?;
            let hashes = q.query_map([], |r| r.get(0))?;
            hashes.collect()
        })?;
        for hash in gone {
            remove_blob(self, &hash)?;
        }
        Ok(())
    }

    /// Keep an embedding of an observed record, one per model.
    pub fn put_vector(
        &self,
        record: &EventId,
        model: &str,
        embedding: &[f32],
    ) -> Result<(), StoreError> {
        if embedding.iter().any(|x| !x.is_finite()) {
            return refuse("an embedding holds a number that is not finite");
        }
        let bytes: Vec<u8> = embedding.iter().flat_map(|x| x.to_le_bytes()).collect();
        self.tx(|tx| {
            let seq = live_record(tx, record)?;
            tx.execute(
                "INSERT INTO vectors (record, model, dims, embedding) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (record, model)
                 DO UPDATE SET dims = excluded.dims, embedding = excluded.embedding",
                params![seq, model, embedding.len() as i64, bytes],
            )
            .sql()?;
            Ok(())
        })
    }

    /// The embeddings of one model, for a scan; erased ones are left out.
    pub fn vectors(&self, model: &str) -> Result<Vec<(EventId, Vec<f32>)>, StoreError> {
        self.read_sql(|c| {
            let mut q = c.prepare(
                "SELECT o.id, v.embedding FROM vectors v JOIN observed o ON o.seq = v.record
                 WHERE v.model = ?1 AND v.embedding IS NOT NULL ORDER BY v.record",
            )?;
            let rows = q.query_map([model], |r| {
                let bytes: Vec<u8> = r.get(1)?;
                let (floats, _) = bytes.as_chunks::<4>();
                let v = floats.iter().map(|c| f32::from_le_bytes(*c)).collect();
                Ok((EventId::new(r.get::<_, String>(0)?), v))
            })?;
            rows.collect()
        })
    }
}

/// A blob's bytes, unsealed with the folder's key when it is sealed.
fn read(root: &Path, key: Option<&Key>, hash: &str) -> Result<Option<Vec<u8>>, StoreError> {
    match fs::read(root.join(folder::BLOBS).join(hash)) {
        Ok(bytes) => cipher::unseal(key, hash, bytes).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(StoreError(e.to_string())),
    }
}

/// A blob's bytes, for a tool that inspects a folder without opening its database: the
/// folder's key is looked for as [`crate::key::find`] does.
pub fn read_blob(root: &Path, hash: &str) -> Result<Option<Vec<u8>>, StoreError> {
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return refuse(format!("`{hash}` is not a blob name"));
    }
    let key = crate::key::find(root).map_err(StoreError)?;
    read(root, key.as_ref(), hash)
}

pub(crate) fn remove_blob(db: &Db, hash: &str) -> Result<(), StoreError> {
    let dir = db.root().join(folder::BLOBS);
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) || dir.is_symlink() {
        return refuse("invalid blob destination");
    }
    match fs::remove_file(dir.join(hash)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(StoreError(e.to_string())),
    }
}
