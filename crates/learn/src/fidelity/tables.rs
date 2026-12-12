//! The gate's own tables, beside learn's (`fidelity_*`). Every row holds ids, dates,
//! numbers and states; no text from a record is kept here.
//!
//! - `fidelity_activations`: each time a set-up took effect. A rollback is a new row.
//! - `fidelity_people`: what the job last read of each person: messages exchanged,
//!   replies, and their place among the people tested first.
//! - `fidelity_jobs`: a test queued for a person under one activation, and what became of
//!   it. At most one is pending per person.
//! - `fidelity_batches`: one run of the harness, which is one run set on the job table.
//! - `fidelity_reads`: each read of a person's newest fifth, claimed before any answer is
//!   loaded, with the cut it was read at. A read is never removed or refunded.
//! - `fidelity_results`: what each read found, under the activation it was claimed for.

use store::Db;

use crate::Result;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS fidelity_activations (
    n INTEGER PRIMARY KEY CHECK (n > 0),
    model TEXT NOT NULL,
    prompts TEXT NOT NULL,
    at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS fidelity_people (
    person TEXT PRIMARY KEY,
    messages INTEGER NOT NULL CHECK (messages >= 0),
    replies INTEGER NOT NULL CHECK (replies >= 0),
    rank INTEGER CHECK (rank IS NULL OR rank > 0),
    at INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS fidelity_jobs (
    id INTEGER PRIMARY KEY,
    person TEXT NOT NULL,
    activation INTEGER NOT NULL REFERENCES fidelity_activations (n),
    state TEXT NOT NULL
        CHECK (state IN ('pending', 'claimed', 'done', 'superseded', 'interrupted')),
    waiting TEXT CHECK (waiting IS NULL OR json_valid(waiting)),
    queued_at INTEGER NOT NULL,
    read INTEGER,
    closed_at INTEGER
) STRICT;
CREATE UNIQUE INDEX IF NOT EXISTS fidelity_jobs_pending
    ON fidelity_jobs (person) WHERE state = 'pending';
CREATE INDEX IF NOT EXISTS fidelity_jobs_person ON fidelity_jobs (person, activation, state);

CREATE TABLE IF NOT EXISTS fidelity_batches (
    n INTEGER PRIMARY KEY,
    activation INTEGER NOT NULL REFERENCES fidelity_activations (n),
    at INTEGER NOT NULL,
    ended INTEGER
) STRICT;

CREATE TABLE IF NOT EXISTS fidelity_reads (
    n INTEGER PRIMARY KEY,
    person TEXT NOT NULL,
    activation INTEGER NOT NULL REFERENCES fidelity_activations (n),
    batch INTEGER NOT NULL REFERENCES fidelity_batches (n),
    seed INTEGER NOT NULL,
    at INTEGER NOT NULL,
    accept_from INTEGER NOT NULL,
    check_from INTEGER NOT NULL CHECK (check_from >= accept_from),
    last_stimulus INTEGER NOT NULL CHECK (last_stimulus >= check_from),
    cases INTEGER NOT NULL,
    last_checked INTEGER,
    UNIQUE (batch, seed)
) STRICT;
CREATE INDEX IF NOT EXISTS fidelity_reads_person ON fidelity_reads (person, at);

CREATE TABLE IF NOT EXISTS fidelity_results (
    read INTEGER PRIMARY KEY REFERENCES fidelity_reads (n),
    person TEXT NOT NULL,
    activation INTEGER NOT NULL REFERENCES fidelity_activations (n),
    verdict TEXT NOT NULL CHECK (verdict IN ('passed', 'failed', 'not_tested_yet', 'interrupted')),
    obsolete INTEGER NOT NULL CHECK (obsolete IN (0, 1)),
    replies INTEGER NOT NULL,
    shortfalls TEXT NOT NULL CHECK (json_valid(shortfalls)),
    numbers TEXT CHECK (numbers IS NULL OR json_valid(numbers)),
    why TEXT,
    at INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS fidelity_results_person ON fidelity_results (person, activation);
";

/// The last table made, so its presence means all are.
const LAST: &str = "fidelity_results";

/// Make the tables if this data folder lacks them.
pub(super) fn make(db: &Db) -> Result<()> {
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
