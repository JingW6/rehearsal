//! `rehearsal wipe`: delete everything (design §11; package 6.3, builds 2 and 8). The
//! data folder's contents and its key go. Exports are yours and stay; the plan lists the
//! ones the app made. Files in `inbox/` that were never imported are yours too: wipe
//! says how many there are and deletes them with the rest.
//!
//! The caller has stopped the server and holds the folder lock.

use std::fs;
use std::io;
use std::path::Path;

use serde::Serialize;

use crate::exports::Export;
use crate::keys;

/// What wipe will delete.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WipePlan {
    pub folder: String,
    /// Files, and their bytes, in the data folder.
    pub files: usize,
    pub bytes: u64,
    /// Files waiting in `inbox/`.
    pub inbox: usize,
    pub snapshots: usize,
    /// Where the key is kept.
    pub key: String,
    /// Exports the app made, which stay.
    pub exports: Vec<Export>,
}

impl WipePlan {
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![
            format!(
                "Everything in {}: {} files, {}",
                self.folder,
                self.files,
                size(self.bytes)
            ),
            format!(
                "{} {}",
                self.snapshots,
                if self.snapshots == 1 {
                    "snapshot"
                } else {
                    "snapshots"
                }
            ),
            format!("The key, from {}", self.key),
        ];
        if self.inbox > 0 {
            lines.push(format!(
                "{} files in inbox/ that were never imported",
                self.inbox
            ));
        }
        for e in &self.exports {
            lines.push(format!(
                "Not deleted: the export {}. It is yours to delete.",
                e.path
            ));
        }
        lines
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / f64::from(1u32 << 30)),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / f64::from(1u32 << 20)),
        b if b >= 1 << 10 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{b} bytes"),
    }
}

fn count(dir: &Path, files: &mut usize, bytes: &mut u64) -> io::Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let meta = entry.metadata()?;
        if meta.is_dir() {
            count(&entry.path(), files, bytes)?;
        } else {
            *files += 1;
            *bytes += meta.len();
        }
    }
    Ok(())
}

/// What wiping the folder at `root` will delete. `exports` are those the app made.
pub fn plan(root: &Path, exports: Vec<Export>) -> io::Result<WipePlan> {
    let (mut files, mut bytes) = (0, 0);
    count(root, &mut files, &mut bytes)?;
    let (mut inbox, mut snapshots, mut ignored) = (0, 0, 0);
    count(
        &root.join(store::folder::FOLDERS[2]),
        &mut inbox,
        &mut ignored,
    )?;
    count(
        &root.join(store::folder::SNAPSHOTS),
        &mut snapshots,
        &mut ignored,
    )?;
    Ok(WipePlan {
        folder: root.display().to_string(),
        files,
        bytes,
        inbox,
        snapshots,
        key: keys::kept_in(),
        exports: exports.into_iter().filter(|e| e.here).collect(),
    })
}

/// Delete the folder's key and everything in it. The folder itself stays, empty, with
/// the lock file the caller holds.
pub fn wipe(root: &Path, keep: &[&str]) -> Result<(), String> {
    keys::delete(root)?;
    for entry in fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if keep.iter().any(|k| name.to_str() == Some(k)) {
            continue;
        }
        let path = entry.path();
        let gone = if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        gone.map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}
