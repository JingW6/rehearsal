//! Copies of content beside the log rows: raw files in `blobs/`, named by their hash and
//! attached to records, and embeddings in the vector table. Erasure clears both.

use std::fs;
use std::io::Write;

use kernel::api::StoreError;
use kernel::nouns::EventId;
use rusqlite::{OptionalExtension, Transaction, params};
use sha2::{Digest, Sha256};

use crate::{Db, Sql, folder, refuse};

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
        if !path.exists() {
            fs::create_dir_all(&dir).map_err(|e| StoreError(e.to_string()))?;
            let partial = dir.join(format!(".{hash}.partial"));
            let mut file = fs::File::create(&partial).map_err(|e| StoreError(e.to_string()))?;
            file.write_all(bytes)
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
        match fs::read(self.root().join(folder::BLOBS).join(hash)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(StoreError(e.to_string())),
        }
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

pub(crate) fn remove_blob(db: &Db, hash: &str) -> Result<(), StoreError> {
    match fs::remove_file(db.root().join(folder::BLOBS).join(hash)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(StoreError(e.to_string())),
    }
}
