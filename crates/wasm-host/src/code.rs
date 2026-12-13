//! The components a code pack lists, and where its installed folder is.
//!
//! A pack's manifest lists each component it carries:
//!
//! ```yaml
//! code:
//!   - component: tally          # its name; `name:` is read the same
//!     kind: observer            # form, observer, source or policy
//!     file: code/tally.wasm     # code/<component>.wasm unless it says
//!     hash: 5f0c…               # the SHA-256 of the file's bytes
//!     reads: [message]          # an observer: the event types it reads
//! ```
//!
//! Package 3.6 keeps that list as one opaque string in the kernel's manifest. It is read
//! here as YAML, which JSON also is.

use std::fs;
use std::path::{Component as Part, Path, PathBuf};

use kernel::schema::Manifest;
use serde::{Deserialize, Serialize};
use store::Db;
use store::rusqlite::OptionalExtension;

use crate::{Kind, Refusal};

/// One component a code pack lists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Component {
    #[serde(alias = "name")]
    pub component: String,
    /// Which extension point it is. A component that does not say is not allowed to run.
    #[serde(default)]
    pub kind: Option<Kind>,
    #[serde(default)]
    pub file: String,
    /// The SHA-256 of the file's bytes, in hex.
    pub hash: String,
    /// An observer's declared reads: the event types it is handed.
    #[serde(default)]
    pub reads: Vec<String>,
}

impl Component {
    /// Its file in the pack.
    pub fn file(&self) -> String {
        if self.file.is_empty() {
            format!("code/{}.wasm", self.component)
        } else {
            self.file.clone()
        }
    }

    /// Whether `name`, as a question or behaviour names it (`pack/name` or `name`), is
    /// this component.
    pub fn is(&self, pack: &str, name: &str) -> bool {
        name == self.component || name == format!("{pack}/{}", self.component)
    }
}

/// The components a manifest's `code` field lists. None for a data-only pack.
pub fn components_of(code: Option<&str>) -> Result<Vec<Component>, Refusal> {
    let Some(code) = code.map(str::trim) else {
        return Ok(Vec::new());
    };
    if matches!(code, "" | "none" | "[]") {
        return Ok(Vec::new());
    }
    let list: Vec<Component> = serde_saphyr::from_str(code)
        .map_err(|e| Refusal::Shape(format!("the pack's code list does not read: {e}")))?;
    for c in &list {
        let ok = !c.component.is_empty()
            && c.component
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "-_".contains(ch));
        if !ok {
            return Err(Refusal::Shape(format!(
                "`{}` is not a component name: letters, digits, - and _",
                c.component
            )));
        }
        let file = c.file();
        let inside = Path::new(&file)
            .components()
            .all(|p| matches!(p, Part::Normal(_)));
        if !inside || file.contains('\\') {
            return Err(Refusal::Shape(format!(
                "component {}: its file must be a path inside the pack",
                c.component
            )));
        }
    }
    Ok(list)
}

/// An installed code pack, as its pin and its folder say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodePack {
    pub pack: String,
    /// The content hash the pack is pinned to: the commit permission belongs to.
    pub pinned: String,
    pub archived: bool,
    pub dir: PathBuf,
    pub components: Vec<Component>,
}

impl CodePack {
    /// A component's bytes, read from the installed folder. A link is not followed.
    pub fn bytes(&self, c: &Component) -> Result<Vec<u8>, Refusal> {
        read(&self.dir, &self.pack, c)
    }
}

/// A component's bytes from a pack folder. A link is not followed.
pub(crate) fn read(dir: &Path, pack: &str, c: &Component) -> Result<Vec<u8>, Refusal> {
    let path = dir.join(c.file());
    let meta = fs::symlink_metadata(&path).map_err(|_| {
        Refusal::Missing(format!(
            "component {} has no file {} in pack {pack}",
            c.component,
            c.file(),
        ))
    })?;
    if !meta.is_file() {
        return Err(Refusal::Missing(format!(
            "component {}: {} is not a plain file",
            c.component,
            c.file()
        )));
    }
    fs::read(&path).map_err(|e| Refusal::Missing(format!("component {}: {e}", c.component)))
}

fn store_error(e: impl std::fmt::Display) -> Refusal {
    Refusal::Missing(format!("the pack record could not be read: {e}"))
}

/// The installed folder whose manifest names `pack`.
fn folder_of(root: &Path, pack: &str) -> Result<(PathBuf, Manifest), Refusal> {
    let packs = root.join("packs");
    let entries = fs::read_dir(&packs)
        .map_err(|_| Refusal::Missing(format!("pack {pack} is not installed")))?;
    for entry in entries.flatten() {
        let dir = entry.path();
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let Ok(text) = fs::read_to_string(dir.join("pack.yaml")) else {
            continue;
        };
        if let Ok(m) = serde_saphyr::from_str::<Manifest>(&text)
            && m.pack == pack
        {
            return Ok((dir, m));
        }
    }
    Err(Refusal::Missing(format!("pack {pack} is not installed")))
}

/// An installed pack's pin, folder and component list.
pub fn code_pack(db: &Db, pack: &str) -> Result<CodePack, Refusal> {
    let pin: Option<(String, bool)> = db
        .read_sql(|c| {
            let installed: bool = c.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='pack_pins')",
                [],
                |r| r.get(0),
            )?;
            if !installed {
                return Ok(None);
            }
            c.query_row(
                "SELECT p.content_hash, i.archived_at IS NOT NULL
                 FROM pack_pins p JOIN pack_installs i USING (pack) WHERE p.pack = ?1",
                [pack],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        })
        .map_err(store_error)?;
    let Some((pinned, archived)) = pin else {
        return Err(Refusal::Missing(format!("pack {pack} is not installed")));
    };
    let (dir, manifest) = folder_of(db.root(), pack)?;
    Ok(CodePack {
        pack: pack.to_owned(),
        pinned,
        archived,
        dir,
        components: components_of(manifest.code.as_deref())?,
    })
}
