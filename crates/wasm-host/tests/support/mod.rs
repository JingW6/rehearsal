//! Test components, written as WebAssembly text and invented for these tests, and a code
//! pack to install them in.
#![allow(dead_code)]

pub mod ledger;

use std::fs;
use std::path::{Path, PathBuf};

use intake::packs::{self, Folder};
use store::Db;
use wasm_host::{Kind, hash_of};

/// Where the component starts handing out memory, past its data.
fn next_free(data_len: usize) -> usize {
    (64 + data_len + 64).next_multiple_of(8)
}

/// A bump allocator over the component's own memory, growing it when it must.
const REALLOC: &str = r#"
    (func $realloc (export "cabi_realloc") (param i32 i32 i32 i32) (result i32)
      (local $p i32) (local $end i32) (local $have i32)
      (local.set $p (i32.and (i32.add (global.get $next) (i32.const 7)) (i32.const -8)))
      (local.set $end (i32.add (local.get $p) (local.get 3)))
      (local.set $have (i32.shl (memory.size) (i32.const 16)))
      (if (i32.gt_u (local.get $end) (local.get $have))
        (then
          (if (i32.eq
                (memory.grow (i32.add (i32.shr_u (i32.sub (local.get $end) (local.get $have)) (i32.const 16)) (i32.const 1)))
                (i32.const -1))
            (then unreachable))))
      (global.set $next (local.get $end))
      (local.get $p))
"#;

/// Text as a WebAssembly string literal.
fn literal(text: &str) -> String {
    text.bytes().map(|b| format!("\\{b:02x}")).collect()
}

/// What the component's function does before it answers.
#[derive(Clone)]
pub enum Body {
    /// Answers `ok(reply)`.
    Reply(String),
    /// Answers `err(reply)`.
    Error(String),
    /// Answers `ok(input)`: the text it was handed (a source: the bytes it was handed).
    Echo,
    /// Never ends.
    Spin,
    /// Asks for this many 64 KiB pages more memory, then answers.
    Grow(u32),
}

/// A component of `kind` that imports `imports` (each an empty instance) and does `body`.
pub fn component(kind: Kind, imports: &[&str], body: Body) -> Vec<u8> {
    shaped(kind, kind, imports, body)
}

/// A component with the function signature of `shape`, exported as `kind`'s interface.
pub fn shaped(shape: Kind, kind: Kind, imports: &[&str], body: Body) -> Vec<u8> {
    let reply = match &body {
        Body::Reply(r) | Body::Error(r) => r.clone(),
        _ => String::new(),
    };
    let start = next_free(reply.len());
    let source = shape == Kind::Source;
    let params = if source {
        "(param i32 i32 i32 i32)"
    } else {
        "(param i32 i32)"
    };
    let (ptr, len) = if source { (2, 3) } else { (0, 1) };
    let answer = match &body {
        Body::Echo => format!(
            "(i32.store8 (i32.const 16) (i32.const 0))
             (i32.store (i32.const 20) (local.get {ptr}))
             (i32.store (i32.const 24) (local.get {len}))"
        ),
        Body::Error(_) => format!(
            "(i32.store8 (i32.const 16) (i32.const 1))
             (i32.store (i32.const 20) (i32.const 64))
             (i32.store (i32.const 24) (i32.const {}))",
            reply.len()
        ),
        _ => format!(
            "(i32.store8 (i32.const 16) (i32.const 0))
             (i32.store (i32.const 20) (i32.const 64))
             (i32.store (i32.const 24) (i32.const {}))",
            reply.len()
        ),
    };
    let before = match &body {
        Body::Spin => "(loop $l (br $l))".to_owned(),
        Body::Grow(pages) => format!("(drop (memory.grow (i32.const {pages})))"),
        _ => String::new(),
    };
    let lifted = if source {
        r#"(param "cursor" string) (param "data" (list u8))"#
    } else {
        r#"(param "x" string)"#
    };
    let imports: String = imports
        .iter()
        .map(|i| format!("(import \"{i}\" (instance))\n"))
        .collect();
    let text = format!(
        r#"(component
  {imports}
  (core module $m
    (memory (export "memory") 1)
    (global $next (mut i32) (i32.const {start}))
    {REALLOC}
    (data (i32.const 64) "{data}")
    (func (export "run") {params} (result i32)
      {before}
      {answer}
      (i32.const 16)))
  (core instance $i (instantiate $m))
  (alias core export $i "memory" (core memory $memory))
  (alias core export $i "cabi_realloc" (core func $realloc))
  (alias core export $i "run" (core func $run))
  (func $f {lifted} (result (result string (error string)))
    (canon lift (core func $run) (memory $memory) (realloc $realloc)))
  (instance $e (export "{function}" (func $f)))
  (export "{interface}" (instance $e)))"#,
        data = literal(&reply),
        function = kind.function(),
        interface = kind.interface(),
    );
    wat::parse_str(text).expect("the test component is valid WebAssembly text")
}

/// A form that sends `call` through the model port it is handed and answers with what came
/// back: the reply on success, the error text on failure.
pub fn form_asking(call: &str) -> Vec<u8> {
    let start = next_free(call.len());
    let text = format!(
        r#"(component
  (import "rehearsal:pack/model@1.0.0" (instance $model
    (export "call" (func (param "call" string) (result (result string (error string)))))))
  (core module $mem
    (memory (export "memory") 1)
    (global $next (mut i32) (i32.const {start}))
    {REALLOC})
  (core instance $mi (instantiate $mem))
  (alias core export $mi "memory" (core memory $memory))
  (alias core export $mi "cabi_realloc" (core func $realloc))
  (alias export $model "call" (func $ask))
  (core func $call (canon lower (func $ask) (memory $memory) (realloc $realloc)))
  (core module $m
    (import "env" "memory" (memory 1))
    (import "env" "call" (func $call (param i32 i32 i32)))
    (data (i32.const 64) "{data}")
    (func (export "run") (param i32 i32) (result i32)
      (call $call (i32.const 64) (i32.const {len}) (i32.const 32))
      (i32.store8 (i32.const 16) (i32.const 0))
      (i32.store (i32.const 20) (i32.load (i32.const 36)))
      (i32.store (i32.const 24) (i32.load (i32.const 40)))
      (i32.const 16)))
  (core instance $i (instantiate $m
    (with "env" (instance (export "memory" (memory $memory)) (export "call" (func $call))))))
  (alias core export $i "run" (core func $run))
  (func $f (param "x" string) (result (result string (error string)))
    (canon lift (core func $run) (memory $memory) (realloc $realloc)))
  (instance $e (export "react" (func $f)))
  (export "rehearsal:pack/form@1.0.0" (instance $e)))"#,
        data = literal(call),
        len = call.len(),
    );
    wat::parse_str(text).expect("the test component is valid WebAssembly text")
}

/// A core module: WebAssembly, but not a component.
pub fn core_module() -> Vec<u8> {
    wat::parse_str("(module (func (export \"read\")))").unwrap()
}

// ---------------------------------------------------------------------------
// A code pack, installed through package 3.6

pub struct Data {
    pub dir: tempfile::TempDir,
    pub db: Db,
}

pub fn fresh() -> Data {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::create(dir.path()).unwrap();
    Data { dir, db }
}

/// One component a test pack carries.
pub struct Code {
    pub name: &'static str,
    pub kind: Kind,
    pub bytes: Vec<u8>,
}

/// The files of a pack named `pack` that settles `pack/ready-v1` with the observer
/// `pack/tally`, carrying `code`. `note` goes in its ODD.md, so a change to it is a new
/// commit that changes no set-up.
pub fn pack_files(pack: &str, code: &[Code], note: &str) -> Vec<(String, Vec<u8>)> {
    let list: Vec<String> = code
        .iter()
        .map(|c| {
            format!(
                "  - {{component: {}, kind: {}, hash: {}, reads: [message]}}\n",
                c.name,
                c.kind,
                hash_of(&c.bytes)
            )
        })
        .collect();
    let mut files = vec![
        (
            "pack.yaml".to_owned(),
            format!(
                "pack: {pack}\nversion: 1.0.0\nkernel: '>=1.0 <2.0'\ncode:\n{}",
                list.concat()
            )
            .into_bytes(),
        ),
        (
            "kinds/batch.yaml".to_owned(),
            format!("kind: {pack}/batch\nversion: 1\n").into_bytes(),
        ),
        (
            "questions/ready.yaml".to_owned(),
            format!(
                "question: {pack}/ready-v1\nabout: {pack}/batch\nanswer: {{outcomes: [\"yes\", \"no\"]}}\nhorizon: 1d\nobserver: {pack}/tally\ncontrolled_by: others\n"
            )
            .into_bytes(),
        ),
        ("ODD.md".to_owned(), note.as_bytes().to_vec()),
    ];
    for c in code {
        files.push((format!("code/{}.wasm", c.name), c.bytes.clone()));
    }
    files
}

/// Install (or upgrade) a pack from its files; the content hash it is pinned to.
pub fn install(db: &Db, files: &[(String, Vec<u8>)]) -> String {
    let mut folder = Folder::new(db).unwrap();
    for (name, bytes) in files {
        folder.put(name, bytes).unwrap();
    }
    let installed = installed(db);
    packs::add(db, folder, &installed).unwrap().1
}

pub fn installed(db: &Db) -> Vec<kernel::schema::Pack> {
    let dir = db.root().join("packs");
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.path().join("pack.yaml").is_file())
        .map(|e| kernel::schema::load_pack(&e.path(), &[]).unwrap())
        .collect()
}

/// The installed folder of `pack`.
pub fn folder(db: &Db, pack: &str) -> PathBuf {
    db.root().join("packs").join(pack)
}

pub fn write(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
}
