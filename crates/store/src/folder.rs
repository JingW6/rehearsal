//! The data folder of section 04, "Where everything is kept".
//!
//! ```text
//! rehearsal.db   every log, projection, job and setting that is not a file below
//! blobs/         raw files and attachments, named by their hash
//! snapshots/     seven daily copies of the database
//! inbox/         files you dropped, until they are imported
//! kinds/         kind and entity files you can edit
//! packs/         installed packs
//! ```

use std::fs;
use std::io;
use std::path::Path;

/// The database file.
pub const DB_FILE: &str = "rehearsal.db";

/// The folders beside it.
pub const FOLDERS: [&str; 5] = ["blobs", "snapshots", "inbox", "kinds", "packs"];

pub const BLOBS: &str = "blobs";
pub const SNAPSHOTS: &str = "snapshots";

/// Make the data folder and any folder it lacks.
pub(crate) fn make(root: &Path) -> io::Result<()> {
    fs::create_dir_all(root)?;
    for folder in FOLDERS {
        fs::create_dir_all(root.join(folder))?;
    }
    Ok(())
}
