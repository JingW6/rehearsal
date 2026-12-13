//! Code is off until you allow it, and permission belongs to one content hash (design §03
//! "Code is opt-in and pinned", §08 "Pack trust and code"; sentences 6 and 13).
//!
//! `rehearsal pack allow <pack>` shows [`review`] first: each component, its kind, its
//! hash, its size and what it imports. Your yes is [`allow`], for the hash you were shown.
//! The permission is kept as a row for that pack and that hash, with the components and
//! their hashes as they were shown. An upgrade re-pins the pack to a new hash, which has
//! no row, so its code is off again; package 3.6's pin turns its `code_allowed` mark off
//! in the same write.

use std::path::PathBuf;

use kernel::nouns::Time;
use serde::Serialize;
use store::Db;
use store::rusqlite::{OptionalExtension, params};

use crate::code::{Component, code_pack};
use crate::{Inspection, Refusal, Wording, inspect};

const TABLE: &str = "CREATE TABLE IF NOT EXISTS code_allowed (
    pack TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    components TEXT NOT NULL,
    allowed_at INTEGER NOT NULL,
    PRIMARY KEY (pack, content_hash)
) STRICT;";

fn store_error(e: impl std::fmt::Display) -> Refusal {
    Refusal::Missing(format!("the permission record could not be read: {e}"))
}

fn tables(db: &Db) -> Result<(), Refusal> {
    db.write_sql(|tx| tx.execute_batch(TABLE))
        .map_err(store_error)
}

/// One component as `pack allow` shows it, with its check.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Reviewed {
    pub component: Component,
    pub file: String,
    /// What it is, or why it may not run.
    pub check: Result<Inspection, String>,
}

/// What `pack allow` prints before it asks.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Review {
    pub pack: String,
    /// The content hash a yes allows.
    pub hash: String,
    pub components: Vec<Reviewed>,
    /// Whether this hash is already allowed.
    pub allowed: bool,
}

impl Review {
    /// Why it cannot be allowed, if it cannot.
    pub fn refused(&self) -> Option<String> {
        self.components.iter().find_map(|r| {
            r.check
                .as_ref()
                .err()
                .map(|why| format!("component {}: {why}", r.component.component))
        })
    }
}

/// Each component of an installed code pack, read from its folder and checked.
pub fn review(db: &Db, pack: &str) -> Result<Review, Refusal> {
    tables(db)?;
    let code = code_pack(db, pack)?;
    if code.archived {
        return Err(Refusal::Off(format!(
            "pack {pack} is archived: nothing of it runs"
        )));
    }
    if code.components.is_empty() {
        return Err(Refusal::Off(format!(
            "pack {pack} carries no code: there is nothing to allow"
        )));
    }
    let components = code
        .components
        .iter()
        .map(|c| {
            let check = match (c.kind, code.bytes(c)) {
                (None, _) => {
                    Err("it does not say its kind: form, observer, source or policy".to_owned())
                }
                (_, Err(e)) => Err(e.to_string()),
                (Some(kind), Ok(bytes)) => {
                    if crate::hash_of(&bytes) != c.hash {
                        Err("its file is not the bytes its pack lists by hash".to_owned())
                    } else {
                        inspect(&bytes, kind).map_err(|e| e.to_string())
                    }
                }
            };
            Reviewed {
                component: c.clone(),
                file: c.file(),
                check,
            }
        })
        .collect();
    let allowed = allowed_at(db, pack, &code.pinned)?.is_some();
    Ok(Review {
        pack: pack.to_owned(),
        hash: code.pinned,
        components,
        allowed,
    })
}

fn allowed_at(db: &Db, pack: &str, hash: &str) -> Result<Option<String>, Refusal> {
    db.read_sql(|c| {
        c.query_row(
            "SELECT components FROM code_allowed WHERE pack = ?1 AND content_hash = ?2",
            params![pack, hash],
            |r| r.get(0),
        )
        .optional()
    })
    .map_err(store_error)
}

/// What your yes allowed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Allowed {
    pub pack: String,
    pub hash: String,
    pub components: Vec<Component>,
}

/// Allow the code of `pack` at the content hash you were shown. Refused if the pack has
/// been re-pinned since, or if any component asks for what the kernel does not hand it.
pub fn allow(db: &Db, pack: &str, shown: &str, now: Time) -> Result<Allowed, Refusal> {
    let review = review(db, pack)?;
    if review.hash != shown {
        return Err(Refusal::Off(format!(
            "pack {pack} changed since it was shown to you: run rehearsal pack allow {pack} again"
        )));
    }
    if let Some(why) = review.refused() {
        return Err(Refusal::Off(format!(
            "the code of {pack} cannot be allowed: {why}"
        )));
    }
    let components: Vec<Component> = review.components.into_iter().map(|r| r.component).collect();
    let list = serde_json::to_string(&components).map_err(store_error)?;
    db.write_sql(|tx| {
        tx.execute(
            "INSERT INTO code_allowed (pack, content_hash, components, allowed_at)
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
            params![pack, shown, list, now.0],
        )?;
        // Package 3.6's mark, for the pack list, at this hash only.
        tx.execute(
            "UPDATE pack_pins SET code_allowed = 1 WHERE pack = ?1 AND content_hash = ?2",
            params![pack, shown],
        )
    })
    .map_err(store_error)?;
    Ok(Allowed {
        pack: pack.to_owned(),
        hash: shown.to_owned(),
        components,
    })
}

/// You allowed this pack's code at the hash it is pinned to now: the components, as they
/// were when you allowed them, and the folder they are read from.
#[derive(Clone, Debug, PartialEq)]
pub struct Permit {
    pub pack: String,
    pub hash: String,
    pub components: Vec<Component>,
    pub dir: PathBuf,
}

/// Whether the code of `pack` may run now, and which.
pub fn permitted(db: &Db, pack: &str) -> Result<Permit, Refusal> {
    permitted_with(db, pack, Wording::FIXED)
}

pub(crate) fn permitted_with(db: &Db, pack: &str, wording: Wording) -> Result<Permit, Refusal> {
    tables(db)?;
    let code = code_pack(db, pack)?;
    if code.archived {
        return Err(Refusal::Off(format!(
            "pack {pack} is archived: nothing of it runs"
        )));
    }
    let off = || {
        Refusal::Off(format!(
            "the code of {pack} is off: allow it with rehearsal pack allow {pack}"
        ))
    };
    if wording.allow_follows_pack {
        // As first worded: a yes to any commit of the pack lets whatever it holds now run.
        let any: bool = db
            .read_sql(|c| {
                c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM code_allowed WHERE pack = ?1)",
                    [pack],
                    |r| r.get(0),
                )
            })
            .map_err(store_error)?;
        if !any {
            return Err(off());
        }
        return Ok(Permit {
            pack: pack.to_owned(),
            hash: code.pinned,
            components: code.components,
            dir: code.dir,
        });
    }
    let list = allowed_at(db, pack, &code.pinned)?.ok_or_else(off)?;
    let components = serde_json::from_str(&list).map_err(store_error)?;
    Ok(Permit {
        pack: pack.to_owned(),
        hash: code.pinned,
        components,
        dir: code.dir,
    })
}
