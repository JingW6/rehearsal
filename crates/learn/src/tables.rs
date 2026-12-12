//! The library's own tables, beside the store's and memory's. Card versions are not here:
//! they are memory's, written through it. Every row here holds ids, numbers and states;
//! the only text is a lesson's, a proposal's and a reason.

use store::Db;

use crate::Result;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS learn_classes (
    entity TEXT NOT NULL,
    target TEXT NOT NULL CHECK (json_valid(target)),
    n INTEGER NOT NULL,
    class TEXT NOT NULL CHECK (class IN ('assumed', 'fitted', 'voice')),
    behaviour TEXT NOT NULL,
    move TEXT NOT NULL CHECK (move IN ('promote', 'demote')),
    template TEXT,
    thin INTEGER NOT NULL CHECK (thin IN (0, 1)),
    scored INTEGER NOT NULL,
    low REAL,
    gap REAL NOT NULL,
    high REAL,
    stated TEXT CHECK (stated IS NULL OR json_valid(stated)),
    why TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (entity, target, n)
) STRICT;

CREATE TABLE IF NOT EXISTS learn_rule_flags (
    rule TEXT NOT NULL,
    entity TEXT NOT NULL,
    forecast TEXT NOT NULL,
    why TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (rule, forecast)
) STRICT;

CREATE TABLE IF NOT EXISTS learn_edits (
    proposal TEXT PRIMARY KEY,
    entity TEXT NOT NULL,
    belief TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('add', 'remove', 'change')),
    base INTEGER NOT NULL,
    state TEXT NOT NULL
        CHECK (state IN ('applied', 'kept', 'rolled_back', 'rejected', 'stale', 'superseded')),
    version INTEGER,
    restored INTEGER,
    evidence TEXT NOT NULL CHECK (json_valid(evidence)),
    held_out TEXT NOT NULL CHECK (json_valid(held_out)),
    base_score REAL,
    edit_score REAL,
    watched TEXT CHECK (watched IS NULL OR json_valid(watched)),
    watch_base REAL,
    watch_edit REAL,
    why TEXT NOT NULL,
    at INTEGER NOT NULL,
    closed_at INTEGER
) STRICT;
CREATE INDEX IF NOT EXISTS learn_edits_entity ON learn_edits (entity, state);

CREATE TABLE IF NOT EXISTS learn_memo (
    proposal TEXT PRIMARY KEY,
    entity TEXT NOT NULL,
    belief TEXT NOT NULL,
    kind TEXT NOT NULL,
    evidence TEXT NOT NULL CHECK (json_valid(evidence)),
    at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS learn_memo_key ON learn_memo (entity, belief, kind, at);

CREATE TABLE IF NOT EXISTS learn_assumed (
    behaviour TEXT NOT NULL,
    entity TEXT NOT NULL,
    version INTEGER NOT NULL,
    range TEXT NOT NULL CHECK (json_valid(range)),
    by TEXT NOT NULL CHECK (by IN ('you', 'proposal')),
    proposal TEXT,
    at INTEGER NOT NULL,
    PRIMARY KEY (behaviour, entity, version)
) STRICT;

CREATE TABLE IF NOT EXISTS learn_assumed_proposals (
    id TEXT PRIMARY KEY,
    behaviour TEXT NOT NULL,
    entity TEXT NOT NULL,
    misses TEXT NOT NULL CHECK (json_valid(misses)),
    suggested TEXT CHECK (suggested IS NULL OR json_valid(suggested)),
    state TEXT NOT NULL CHECK (state IN ('proposed', 'accepted', 'declined')),
    at INTEGER NOT NULL,
    decided_at INTEGER
) STRICT;

CREATE TABLE IF NOT EXISTS learn_lessons (
    id TEXT PRIMARY KEY,
    version INTEGER NOT NULL,
    text TEXT NOT NULL,
    origin TEXT NOT NULL CHECK (origin IN ('ledger', 'text', 'model')),
    state TEXT NOT NULL CHECK (state IN ('active', 'retired')),
    helped INTEGER NOT NULL DEFAULT 0,
    harmed INTEGER NOT NULL DEFAULT 0,
    at INTEGER NOT NULL,
    retired_at INTEGER
) STRICT;

CREATE TABLE IF NOT EXISTS learn_lesson_versions (
    lesson TEXT NOT NULL,
    version INTEGER NOT NULL,
    text TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (lesson, version)
) STRICT;

CREATE TABLE IF NOT EXISTS learn_lesson_uses (
    lesson TEXT NOT NULL,
    forecast TEXT NOT NULL,
    at INTEGER NOT NULL,
    counted TEXT CHECK (counted IS NULL OR counted IN ('helped', 'harmed', 'even')),
    PRIMARY KEY (lesson, forecast)
) STRICT;

CREATE TABLE IF NOT EXISTS learn_proposals (
    id TEXT PRIMARY KEY,
    week INTEGER NOT NULL UNIQUE,
    change TEXT NOT NULL CHECK (json_valid(change)),
    reason TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('proposed', 'rejected', 'applied', 'declined')),
    current REAL,
    candidate REAL,
    accepted_on INTEGER,
    at INTEGER NOT NULL,
    decided_at INTEGER
) STRICT;

CREATE TABLE IF NOT EXISTS learn_prompt_sets (
    version INTEGER PRIMARY KEY,
    id TEXT NOT NULL,
    prompts TEXT NOT NULL CHECK (json_valid(prompts)),
    fields TEXT NOT NULL CHECK (json_valid(fields)),
    proposal TEXT NOT NULL,
    at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS learn_fits (
    behaviour TEXT NOT NULL,
    template TEXT NOT NULL,
    entity TEXT NOT NULL,
    version INTEGER NOT NULL,
    rate REAL NOT NULL CHECK (rate >= 0 AND rate <= 1),
    n INTEGER NOT NULL,
    pooled REAL NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (behaviour, template, entity, version)
) STRICT;

CREATE TABLE IF NOT EXISTS learn_calibrations (
    setup TEXT NOT NULL,
    version INTEGER NOT NULL,
    a REAL NOT NULL,
    b REAL NOT NULL,
    fitted_on INTEGER NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (setup, version)
) STRICT;

CREATE TABLE IF NOT EXISTS learn_gates (
    what TEXT NOT NULL,
    kept INTEGER NOT NULL CHECK (kept IN (0, 1)),
    current REAL NOT NULL,
    candidate REAL NOT NULL,
    tuned_on INTEGER NOT NULL,
    accepted_on INTEGER NOT NULL,
    at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS learn_gates_what ON learn_gates (what, at);

CREATE TABLE IF NOT EXISTS learn_references (
    pack TEXT NOT NULL,
    name TEXT NOT NULL,
    hash TEXT NOT NULL,
    reference TEXT NOT NULL CHECK (json_valid(reference)),
    pinned INTEGER NOT NULL CHECK (pinned IN (0, 1)),
    at INTEGER NOT NULL,
    PRIMARY KEY (pack, name, hash)
) STRICT;

CREATE TABLE IF NOT EXISTS learn_reference_replaced (
    pack TEXT NOT NULL,
    name TEXT NOT NULL,
    key TEXT NOT NULL,
    hash TEXT NOT NULL,
    value REAL NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (pack, name, key, hash)
) STRICT;

CREATE TABLE IF NOT EXISTS learn_reruns (
    behaviour TEXT NOT NULL,
    kind TEXT NOT NULL,
    kind_hash TEXT NOT NULL,
    passed INTEGER CHECK (passed IS NULL OR passed IN (0, 1)),
    why TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (behaviour, kind, kind_hash)
) STRICT;
";

/// The last table made, so its presence means all are.
const LAST: &str = "learn_reruns";

/// Make the tables if this data folder lacks them.
pub(crate) fn make(db: &Db) -> Result<()> {
    let have: bool = db.read_sql(|c| {
        c.query_row(
            "SELECT count(*) = 1 FROM sqlite_schema WHERE name = ?1",
            [LAST],
            |r| r.get(0),
        )
    })?;
    if !have {
        db.write_sql(|tx| tx.execute_batch(SCHEMA))?;
    }
    Ok(())
}
