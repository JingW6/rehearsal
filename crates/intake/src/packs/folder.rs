//! Assemble one snapshot away from packs/. Only the files actually checked
//! can be published. Hash sorted paths and file hashes as canonical JSON.
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
};
use store::Db;
use tempfile::TempDir;

pub struct Folder {
    temp: TempDir,
    files: BTreeMap<String, [u8; 32]>,
}

fn relative(path: &Path) -> Result<()> {
    ensure!(
        !path.as_os_str().is_empty()
            && path.components().all(|p| matches!(p, Component::Normal(_))),
        "Expected a path within the pack"
    );
    Ok(())
}

impl Folder {
    pub fn new(db: &Db) -> Result<Self> {
        let temp = tempfile::Builder::new()
            .prefix(".pack-")
            .tempdir_in(db.root())?;
        fs::create_dir(temp.path().join("new"))?;
        Ok(Self {
            temp,
            files: BTreeMap::new(),
        })
    }

    pub fn path(&self) -> PathBuf {
        self.temp.path().join("new")
    }

    pub fn put(&mut self, name: &str, bytes: &[u8]) -> Result<()> {
        ensure!(
            !name.contains('\\') && name.split('/').all(|part| !matches!(part, "" | "." | "..")),
            "Invalid pack file name"
        );
        relative(Path::new(name))?;
        let dest = self.path().join(name);
        fs::create_dir_all(dest.parent().unwrap())?;
        fs::File::create_new(dest)?.write_all(bytes)?;
        self.files.insert(name.into(), Sha256::digest(bytes).into());
        Ok(())
    }

    pub fn copy(db: &Db, source: &Path) -> Result<Self> {
        let mut folder = Self::new(db)?;
        let source = source.canonicalize().context("Pack folder not found")?;
        ensure!(
            source.join("pack.yaml").is_file(),
            "Select a folder containing pack.yaml"
        );
        ensure!(
            !db.root().canonicalize()?.starts_with(&source),
            "The pack cannot contain the data folder"
        );
        folder.walk(&source, &source)?;
        Ok(folder)
    }

    fn walk(&mut self, root: &Path, dir: &Path) -> Result<()> {
        for e in fs::read_dir(dir)? {
            let e = e?;
            let path = e.path();
            let kind = e.file_type()?;
            if kind.is_dir() {
                self.walk(root, &path)?;
            } else {
                ensure!(kind.is_file(), "Only regular files are allowed in a pack");
                let name = path
                    .strip_prefix(root)?
                    .to_str()
                    .context("Invalid file name")?
                    .replace(std::path::MAIN_SEPARATOR, "/");
                self.put(&name, &fs::read(path)?)?;
            }
        }
        Ok(())
    }

    pub fn hash(&self) -> String {
        kernel::ledger::digest(&self.files)
    }

    // The public kernel manifest holds code as one opaque string. Preserve a
    // component list as JSON in that field for the loader. The pin always
    // hashes the supplied bytes, before this conversion.
    pub(super) fn prepare_manifest(&self) -> Result<()> {
        let path = self.path().join("pack.yaml");
        let raw = fs::read_to_string(&path).context("Select a folder containing pack.yaml")?;
        let mut doc: serde_json::Value = serde_saphyr::from_str(&raw)?;
        if doc["code"].is_array() {
            doc["code"] = serde_json::Value::String(doc["code"].to_string());
            fs::write(path, serde_saphyr::to_string(&doc)?)?;
        }
        Ok(())
    }

    pub(super) fn check_fixture(&self) -> Result<()> {
        // The kernel reads the expected log relative to fixtures/.
        let run = self.path().join("fixtures/run.yaml");
        if run.is_file() {
            #[derive(serde::Deserialize)]
            struct Run {
                expected: String,
                runs: u64,
            }
            if let Ok(f) = serde_saphyr::from_str::<Run>(&fs::read_to_string(run)?) {
                relative(Path::new(&f.expected))?;
                ensure!(
                    f.runs > 0 && f.runs <= 10_000,
                    "Expected 1 to 10000 fixture runs"
                );
            }
        }
        Ok(())
    }

    pub fn publish(self, target: &Path, save: impl FnOnce() -> Result<()>) -> Result<()> {
        let old = self.temp.path().join("old");
        let replacing = target.try_exists()?;
        if replacing {
            ensure!(
                target.symlink_metadata()?.is_dir() && target.join("pack.yaml").is_file(),
                "Refusing to replace a folder that is not an installed pack"
            );
            fs::rename(target, &old)?;
        }
        let result = fs::rename(self.path(), target)
            .map_err(anyhow::Error::from)
            .and_then(|()| save());
        if result.is_err() {
            if target.try_exists()? {
                fs::rename(target, self.path())?;
            }
            if replacing {
                fs::rename(old, target)?;
            }
        }
        result
    }
}
