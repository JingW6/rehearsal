//! Shared by the schedule crate's tests: fresh data folders and times. None of this is
//! crate code.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use kernel::nouns::Time;
use store::Db;

pub fn t(s: &str) -> Time {
    Time::parse(s).expect("a valid time")
}

/// A new, empty folder under the target's scratch space, unique to this process and call.
pub fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("schedule")
        .join(format!("{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// A data folder made for this test.
pub fn fresh(name: &str) -> Db {
    Db::create(&scratch(name)).expect("a new data folder")
}

/// A data folder copied from one made once per test binary: the same empty database,
/// without building the schema again. For the property tests, which make thousands.
pub fn copied(name: &str) -> Db {
    static TEMPLATE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let template = TEMPLATE.get_or_init(|| {
        let root = scratch("template");
        drop(Db::create(&root).expect("a template data folder"));
        root
    });
    let root = scratch(name);
    fs::create_dir_all(&root).unwrap();
    fs::copy(
        template.join(store::folder::DB_FILE),
        root.join(store::folder::DB_FILE),
    )
    .unwrap();
    Db::open(&root).expect("a copied data folder")
}
