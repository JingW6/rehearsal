//! The screens built by `web/` (package 1.5) go inside the binary (package 2.4,
//! sentence 1): every file under `web/dist` is embedded with `include_bytes!`, so the
//! binary serves every screen with no file beside it.
//!
//! The fixtures under `web/dist/fixtures` are invented data for the screens' own tests;
//! they stay out of the binary, which shows only what the store holds.
//!
//! Build the screens first: `npm ci && npm run build` in `web/`, as `./preflight` does.
//! Without them the binary still builds, serves no screen, and says so.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if dir == root && entry.file_name() == "fixtures" {
                continue;
            }
            walk(root, &path, out);
        } else if let Ok(rel) = path.strip_prefix(root) {
            let rel = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push((rel, path));
        }
    }
}

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let dist = manifest.join("../../web/dist");
    println!("cargo:rerun-if-changed={}", dist.display());
    println!("cargo:rerun-if-changed=build.rs");

    let mut files = Vec::new();
    if dist.join("index.html").is_file() {
        let dist = dist.canonicalize().expect("web/dist resolves");
        walk(&dist, &dist, &mut files);
    } else {
        println!(
            "cargo:warning=web/dist is missing, so this binary serves no screen. \
             Build the screens with `npm ci && npm run build` in web/, then build again."
        );
    }
    files.sort();

    let mut code = String::from(
        "/// Every file of `web/dist`, by its path there, in path order.\n\
         pub(crate) static FILES: &[(&str, &[u8])] = &[\n",
    );
    for (rel, path) in &files {
        code.push_str(&format!(
            "    ({rel:?}, include_bytes!({:?})),\n",
            path.display().to_string()
        ));
    }
    code.push_str("];\n");
    let out = PathBuf::from(env::var("OUT_DIR").expect("set by cargo")).join("screens.rs");
    fs::write(out, code).expect("the file list is written");
}
