//! Done when 4: a pack fails validation when it has an unknown grounding, a choice that
//! sets no input a behaviour declared settable, or no "do nothing" choice.

mod support;

use std::fs;

use kernel::schema::load_pack;
use support::{edit, toy_copy};

fn reasons(dir: &std::path::Path) -> String {
    match load_pack(dir, &[]) {
        Ok(_) => panic!("{} loaded, and it should not", dir.display()),
        Err(e) => e.reasons.join("\n"),
    }
}

#[test]
fn an_unchanged_copy_loads() {
    let dir = toy_copy("unchanged");
    load_pack(&dir, &[]).expect("an unchanged copy of the toy pack loads");
}

#[test]
fn an_unknown_grounding_fails() {
    let dir = toy_copy("unknown-grounding");
    edit(
        &dir,
        "behaviours/pump_fill.yaml",
        "grounding: assumed",
        "grounding: guessed",
    );
    let why = reasons(&dir);
    assert!(
        why.contains("pump_fill.yaml") && why.contains("guessed"),
        "{why}"
    );
}

#[test]
fn a_choice_that_sets_no_settable_input_fails() {
    let dir = toy_copy("unsettable-input");
    edit(&dir, "choices/boost.yaml", "input: rate", "input: colour");
    let why = reasons(&dir);
    assert!(
        why.contains("_toy/boost") && why.contains("colour") && why.contains("settable"),
        "{why}"
    );
}

#[test]
fn a_pack_without_a_do_nothing_choice_fails() {
    let dir = toy_copy("no-do-nothing");
    fs::remove_file(dir.join("choices/wait.yaml")).unwrap();
    edit(&dir, "pack.yaml", ", _toy/wait]", "]");
    let why = reasons(&dir);
    assert!(
        why.contains("_toy/pump") && why.contains("do nothing"),
        "{why}"
    );
}

#[test]
fn a_loose_kind_file_loads_into_the_implicit_pack_yours() {
    use kernel::schema::load_kind_file;
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("kind-files");
    fs::create_dir_all(&dir).unwrap();
    let kind = "kind: yours/shelf\nversion: 1\nkeys: [label]\nattributes:\n  books:\n    type: number\n    unit: count\n    observer: {count: {event: yours/shelved}}\nevents:\n  yours/shelved: {version: 1}\n";
    let path = dir.join("shelf.yaml");
    fs::write(&path, kind).unwrap();
    let pack = load_kind_file(&path).expect("a valid kind file loads");
    assert_eq!(pack.manifest.pack, "yours");
    assert!(pack.schema.kinds.contains_key(&"yours/shelf".into()));

    // A kind file of your own cannot shadow a shipped kind: its names are yours/...
    let bare = dir.join("bare.yaml");
    fs::write(&bare, kind.replace("yours/shelf", "shelf")).unwrap();
    let why = load_kind_file(&bare).unwrap_err().reasons.join("\n");
    assert!(why.contains("`shelf` is not named pack/name"), "{why}");
}
