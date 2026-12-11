//! Done when 1: `cargo tree -p kernel` lists no other crate of this workspace.

use std::path::Path;
use std::process::Command;

fn cargo(args: &[&str]) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("cargo runs");
    assert!(
        out.status.success(),
        "cargo {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf-8")
}

#[test]
fn cargo_tree_of_the_kernel_lists_no_other_crate_of_this_workspace() {
    let metadata: serde_json::Value = serde_json::from_str(&cargo(&[
        "metadata",
        "--format-version",
        "1",
        "--no-deps",
        "--offline",
    ]))
    .expect("cargo metadata is JSON");
    let members: Vec<String> = metadata["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .map(|p| p["name"].as_str().expect("name").to_owned())
        .collect();
    assert!(members.iter().any(|m| m == "kernel"));

    let tree = cargo(&[
        "tree",
        "-p",
        "kernel",
        "--prefix",
        "none",
        "--format",
        "{p}",
        "--offline",
    ]);
    let listed: Vec<&str> = tree
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(
        listed.first(),
        Some(&"kernel"),
        "cargo tree starts at the kernel"
    );

    let inside: Vec<&&str> = listed[1..]
        .iter()
        .filter(|name| members.iter().any(|m| m == *name))
        .collect();
    assert!(
        inside.is_empty(),
        "the kernel depends on workspace crates: {inside:?}"
    );
}
