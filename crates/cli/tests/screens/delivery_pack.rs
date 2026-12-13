//! #31 · package 5.3, Builds 5. The fourth pack through the real binary: `rehearsal pack
//! add` installs it from a folder outside the data folder, as it would any pack, and
//! World · Packs shows it at tier 2 under the hash it printed.
use super::*;

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &dest);
        } else {
            fs::copy(entry.path(), dest).unwrap();
        }
    }
}

#[test]
fn pack_add_installs_the_delivery_pack_and_world_shows_it_at_tier_2() {
    let f = Folder {
        root: scratch("delivery"),
        exe: env!("CARGO_BIN_EXE_rehearsal").into(),
    };
    ok(rehearsal(&f.root, &["up"]));
    let outside = scratch("delivery-pack");
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/delivery"),
        &outside,
    );

    let out = ok(rehearsal(
        &f.root,
        &["pack", "add", outside.to_str().unwrap()],
    ));
    let hash = out
        .trim()
        .strip_prefix("Installed delivery · ")
        .unwrap_or_else(|| panic!("{out}"));
    let pinned: String = Db::open(&f.root)
        .unwrap()
        .read_sql(|c| {
            c.query_row(
                "SELECT content_hash FROM pack_pins WHERE pack='delivery'",
                [],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(pinned, hash);

    let file = folder::read_server_file(&f.root).unwrap();
    let (code, _, body) = get(
        file.port,
        "/view/world",
        &[("Authorization", format!("Bearer {}", file.token))],
    );
    assert_eq!(code, 200, "{}", String::from_utf8_lossy(&body));
    let world: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let packs = world["panels"]["packs"]["data"]["items"]
        .as_array()
        .unwrap();
    let row = packs
        .iter()
        .find(|p| p["name"] == "delivery")
        .unwrap_or_else(|| panic!("{packs:#?}"));
    assert_eq!(row["tier"], 2, "{row}");
    let kinds = world["panels"]["kinds"]["data"]["items"]
        .as_array()
        .unwrap();
    for kind in ["delivery/order", "delivery/supplier"] {
        assert!(
            kinds.iter().any(|k| k["name"] == kind),
            "{kind}: {kinds:#?}"
        );
    }
}
