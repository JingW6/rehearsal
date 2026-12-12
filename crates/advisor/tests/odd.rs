//! `docs/ODD.md` describes the model in the ODD protocol for the engine version this
//! build runs (Build 11): a section for `kernel::KERNEL_VERSION`, with purpose, entities,
//! scheduling, initialisation, inputs and submodels.

use std::path::Path;

#[test]
fn the_odd_document_has_a_section_for_this_engine_version() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/ODD.md");
    let text = std::fs::read_to_string(&path).expect("docs/ODD.md is there");
    let heading = format!("## Engine {}", kernel::KERNEL_VERSION);
    let start = text
        .lines()
        .position(|l| l.trim() == heading)
        .unwrap_or_else(|| panic!("no `{heading}` in docs/ODD.md"));
    let section: Vec<&str> = text
        .lines()
        .skip(start + 1)
        .take_while(|l| !l.starts_with("## "))
        .collect();
    let mut found = Vec::new();
    for part in [
        "Purpose",
        "Entities",
        "Scheduling",
        "Initialisation",
        "Inputs",
        "Submodels",
    ] {
        let at = section
            .iter()
            .position(|l| l.trim() == format!("### {part}"))
            .unwrap_or_else(|| panic!("no `### {part}` under `{heading}`"));
        let body = section[at + 1..]
            .iter()
            .take_while(|l| !l.starts_with("### "))
            .filter(|l| !l.trim().is_empty())
            .count();
        assert!(body > 0, "`### {part}` under `{heading}` is empty");
        found.push(at);
    }
    assert!(
        found.windows(2).all(|w| w[0] < w[1]),
        "the parts are in the protocol's order"
    );
}
