//! The kernel contract is tagged 1.0 (#31, after the fourth pack): the surface and the
//! kernel name the same version, and every pack shipped in `packs/` loads on it.

use std::fs;
use std::path::Path;

use kernel::KERNEL_VERSION;
use kernel::api::API_VERSION;
use kernel::schema::{Pack, load_pack};

#[test]
fn the_contract_is_frozen_at_1_0_and_every_shipped_pack_loads_on_it() {
    assert_eq!(KERNEL_VERSION, "1.0.0");
    assert_eq!(API_VERSION, KERNEL_VERSION);

    let packs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs");
    let mut dirs: Vec<_> = fs::read_dir(&packs)
        .expect("packs/")
        .map(|e| e.expect("an entry").path())
        .filter(|p| p.join("pack.yaml").is_file())
        .collect();
    dirs.sort();
    assert!(dirs.len() >= 5, "only {} packs", dirs.len());
    // Each pack loads with the packs its `uses:` line names, so one that uses another
    // waits until the other has loaded.
    let mut loaded: Vec<Pack> = Vec::new();
    let mut left = dirs;
    while !left.is_empty() {
        let before = left.len();
        let mut failed = Vec::new();
        for dir in left {
            let text = fs::read_to_string(dir.join("pack.yaml")).expect("pack.yaml");
            let named: Vec<&str> = text
                .lines()
                .find_map(|l| l.strip_prefix("uses:"))
                .map(|l| {
                    l.trim()
                        .trim_matches(['[', ']'])
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let uses: Vec<&Pack> = loaded
                .iter()
                .filter(|p| named.contains(&p.manifest.pack.as_str()))
                .collect();
            if uses.len() < named.len() {
                failed.push((dir, format!("waits for {named:?}")));
                continue;
            }
            match load_pack(&dir, &uses) {
                Ok(pack) => loaded.push(pack),
                Err(e) => failed.push((dir, format!("{e:?}"))),
            }
        }
        assert!(
            failed.len() < before,
            "these packs do not load on kernel {KERNEL_VERSION}: {:?}",
            failed
                .iter()
                .map(|(d, e)| format!("{}: {e}", d.display()))
                .collect::<Vec<_>>()
        );
        left = failed.into_iter().map(|(d, _)| d).collect();
    }
}
