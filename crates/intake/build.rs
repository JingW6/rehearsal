// Embed the complete folders, including the fixtures used on first install.
use std::{env, fs, path::Path};

fn embed(root: &Path, dir: &Path, out: &mut String) {
    let mut entries = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect::<Vec<_>>();
    entries.sort();
    for file in entries {
        if file.is_symlink() || file.ends_with(".DS_Store") || file.ends_with(".git") {
            continue;
        }
        if file.is_dir() {
            embed(root, &file, out);
        } else {
            let name = file
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            out.push_str(&format!("({name:?}, include_bytes!({file:?})),\n"));
        }
    }
}

fn main() {
    let root = Path::new("../../packs").canonicalize().unwrap();
    println!("cargo:rerun-if-changed={}", root.display());
    let mut code = String::from("&[\n");
    embed(&root, &root, &mut code);
    code.push(']');
    fs::write(
        Path::new(&env::var_os("OUT_DIR").unwrap()).join("packs.rs"),
        code,
    )
    .unwrap();
}
