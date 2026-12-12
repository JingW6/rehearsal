//! Issue 63, with #36: a pack's install record holds whether it is archived (design §08
//! "Pack install": installed, then archived when you uninstall it). The store keeps the
//! mark; the scoring loop reads it and opens nothing new from an archived pack.

mod support;

use std::collections::BTreeSet;

use store::Db;
use support::*;

fn archived_at(db: &Db, pack: &str) -> Vec<i64> {
    db.read_sql(|c| {
        let mut q = c.prepare("SELECT archived_at FROM pack_installs WHERE pack = ?1")?;
        let rows = q.query_map([pack], |r| r.get(0))?;
        rows.collect()
    })
    .unwrap()
}

#[test]
fn an_archived_pack_stays_archived_from_the_first_time() {
    let db = fresh("pack-archived");
    assert_eq!(db.archived_packs().unwrap(), BTreeSet::new());

    let first = t("2026-12-01T10:00:00Z");
    db.archive_pack("plan", first).unwrap();
    assert_eq!(
        db.archived_packs().unwrap(),
        BTreeSet::from(["plan".to_owned()])
    );

    // Archiving it again keeps the first time, in its one row.
    db.archive_pack("plan", t("2026-12-02T10:00:00Z")).unwrap();
    assert_eq!(archived_at(&db, "plan"), vec![first.0]);

    // A pack is named.
    assert!(db.archive_pack("", first).is_err());

    // The mark is in the database: a restart reads it.
    let root = db.root().to_path_buf();
    drop(db);
    let db = Db::open(&root).unwrap();
    assert_eq!(
        db.archived_packs().unwrap(),
        BTreeSet::from(["plan".to_owned()])
    );
}
