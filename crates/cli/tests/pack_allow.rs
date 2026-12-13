//! Package 6.2, sentence 13, end to end with the real `rehearsal` binary: `pack allow`
//! prints the components first and asks, a yes allows the code of the hash it showed, and
//! an update turns it off again (done when 1).

#[path = "../../wasm-host/tests/support/mod.rs"]
#[allow(dead_code, unused_imports)]
mod support;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use store::Db;
use support::{Body, Code, component, pack_files};
use wasm_host::{Kind, hash_of};

struct Folder {
    root: PathBuf,
}

impl Folder {
    fn new(name: &str) -> Folder {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("cli")
            .join(format!("{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        Folder { root }
    }

    /// The binary on this folder, with `input` on its standard input.
    fn run(&self, args: &[&str], input: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rehearsal"))
            .arg("--data")
            .arg(&self.root)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("the binary runs");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    /// Write the pack's files to a folder of their own and install it.
    fn add(&self, files: &[(String, Vec<u8>)], name: &str) {
        let from = self.root.with_extension(name);
        let _ = fs::remove_dir_all(&from);
        for (path, bytes) in files {
            let path = from.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        ok(self.run(&["pack", "add", from.to_str().unwrap()], ""));
    }

    fn may_run(&self, pack: &str) -> Result<String, String> {
        let db = Db::open(&self.root).unwrap();
        wasm_host::permitted(&db, pack)
            .map(|p| p.hash)
            .map_err(|e| e.to_string())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = self.run(&["down"], "");
    }
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(out: Output) -> String {
    assert!(out.status.success(), "{}", text(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn tally(says: &str) -> Code {
    Code {
        name: "tally",
        kind: Kind::Observer,
        bytes: component(Kind::Observer, &[], Body::Reply(says.into())),
    }
}

#[test]
fn pack_allow_prints_the_components_asks_and_allows_only_the_hash_it_showed() {
    let f = Folder::new("allow");
    let code = tally("yes");
    f.add(
        &pack_files("tp", std::slice::from_ref(&code), "first"),
        "one",
    );
    let first = f.may_run("tp").expect_err("code is off until you allow it");
    assert!(first.contains("rehearsal pack allow tp"), "{first}");

    // A no leaves it off; the components were printed before the question.
    let said = ok(f.run(&["pack", "allow", "tp"], "n\n"));
    let listed = said.find("tally  observer  code/tally.wasm").expect(&said);
    let asked = said.find("[y/N]").expect(&said);
    assert!(listed < asked, "{said}");
    assert!(
        said.contains(&format!("sha256:{}", hash_of(&code.bytes))),
        "{said}"
    );
    assert!(said.contains("imports nothing"), "{said}");
    assert!(said.contains("stays off"), "{said}");
    assert!(f.may_run("tp").is_err());

    // A yes allows the hash the pack is pinned to.
    let said = ok(f.run(&["pack", "allow", "tp"], "y\n"));
    let pinned = f.may_run("tp").expect(&said);
    assert!(said.contains(&format!("Allowed tp · {pinned}")), "{said}");
    assert!(said.starts_with(&format!("tp · {pinned}\n")), "{said}");

    // An update is a new hash, and its code is off again until you say yes to it.
    f.add(&pack_files("tp", &[code], "second"), "two");
    let off = f
        .may_run("tp")
        .expect_err("permission does not survive an update");
    assert!(off.contains("is off"), "{off}");
    let said = ok(f.run(&["pack", "allow", "tp"], "y\n"));
    let second = f.may_run("tp").expect(&said);
    assert_ne!(second, pinned);
}

#[test]
fn pack_allow_refuses_a_component_that_asks_for_a_file_without_asking_you() {
    let f = Folder::new("refuse");
    let reader = Code {
        name: "tally",
        kind: Kind::Observer,
        bytes: component(
            Kind::Observer,
            &["wasi:filesystem/types@0.2.0"],
            Body::Reply("yes".into()),
        ),
    };
    f.add(&pack_files("tp", &[reader], "first"), "one");
    let out = f.run(&["pack", "allow", "tp"], "y\n");
    let said = text(&out);
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("refused: it asks for a file"), "{said}");
    assert!(!said.contains("[y/N]"), "{said}");
    assert!(f.may_run("tp").is_err());
}
