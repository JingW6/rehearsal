//! `rehearsal add <file>` (sentence 9): one file read through an importer of package 1.2
//! and stored as one sync of its source. The file is kept in `blobs/` by its hash, and
//! every record read from it points there (sentence 10).
//!
//! A file handed in for a source not yet added adds it, reading everyone in the file:
//! you chose the file. Its scope can then be narrowed with `rehearsal scope`.

use std::path::PathBuf;

use kernel::nouns::{SourceId, Time};
use privacy::{Book, Marks, On, Route, Rule};
use sources::files::{FileSource, Format, Options, Receipt};
use store::Db;

use crate::commit::Counts;
use crate::job::{self, Claim};
use crate::stage::Raw;
use crate::{Hooks, Ingest, IngestError, Result};

/// One file to add.
#[derive(Clone, Debug, PartialEq)]
pub struct AddFile {
    pub path: PathBuf,
    pub format: Format,
    pub options: Options,
    pub source: SourceId,
}

/// What adding a file did.
#[derive(Clone, Debug, PartialEq)]
pub struct Added {
    pub receipt: Receipt,
    pub counts: Counts,
    /// Whether the source was added for this file.
    pub source_added: bool,
}

/// Read a file and store its records. A file that cannot be read stores nothing, and
/// the error carries the receipt's account of what was not read.
pub fn add_file(db: &Db, add: &AddFile, hooks: &dyn Hooks, now: Time) -> Result<Added> {
    let ingest = Ingest::open(db)?;
    let reader = FileSource::new(add.source.clone(), &add.path, add.format.clone(), now)
        .with_options(add.options.clone());
    let import = reader
        .import()
        .map_err(|receipt| IngestError::Invalid(receipt.to_string()))?;
    let book = Book::open(db)?;
    let source_added = match book.get(&add.source)? {
        Some(scope) => {
            scope
                .may_read(Route::Direct)
                .map_err(IngestError::Refused)?;
            false
        }
        None => {
            book.add(&add.source, Marks::default(), now)?;
            book.allow(&add.source, &Rule::new(On::All, ""))?;
            true
        }
    };
    let lease = match job::claim(db, &add.source, now)? {
        Claim::Taken(lease) => lease,
        Claim::Busy => {
            return Err(IngestError::Refused(format!(
                "a sync of {} is running; add the file again when it ends",
                add.source
            )));
        }
    };
    let result = (|| {
        let mut part = ingest.read(&add.source, &reader, now)?;
        for s in &mut part.staged {
            s.raw = Raw::File {
                path: add.path.clone(),
                hash: import.receipt.sha256.clone(),
            };
        }
        let batch = ingest.batch(vec![part])?;
        ingest.commit(&batch, hooks, now)
    })();
    job::finish(
        db,
        lease,
        result.as_ref().map(|_| ()).map_err(ToString::to_string),
        now,
    )?;
    let committed = result?;
    Ok(Added {
        receipt: import.receipt,
        counts: committed
            .counts
            .get(&add.source)
            .copied()
            .unwrap_or_default(),
        source_added,
    })
}
