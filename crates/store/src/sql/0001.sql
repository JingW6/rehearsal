-- Migration 1: the first schema (design §04 "Where everything is kept", package 0.2).
--
-- Guarantee 1, append-only except erasure, is held by the database itself: every log
-- table has a trigger that refuses a delete, and refuses an update unless it has the one
-- shape erasure gives it: the content removed, a marker set, and everything else as it
-- was. Each table keeps a `seq` in the order rows were appended.

-- The three event logs, kept apart: one table each, never mixed. Only the observed log
-- keys a record by its id; runs of different frames reuse ids such as `run0-1`.

CREATE TABLE observed (
    seq INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE CHECK (id <> ''),
    type TEXT NOT NULL,
    at INTEGER NOT NULL,
    recorded_at INTEGER NOT NULL,
    entities TEXT NOT NULL CHECK (json_valid(entities)),
    fields TEXT NOT NULL CHECK (json_valid(fields)),
    content_key TEXT UNIQUE,
    supersedes TEXT,
    deleted INTEGER NOT NULL CHECK (deleted IN (0, 1)),
    erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1))
) STRICT;
CREATE INDEX observed_recorded ON observed (recorded_at);
CREATE INDEX observed_supersedes ON observed (supersedes);

CREATE TABLE proposed (
    seq INTEGER PRIMARY KEY,
    id TEXT NOT NULL CHECK (id <> ''),
    type TEXT NOT NULL,
    at INTEGER NOT NULL,
    recorded_at INTEGER NOT NULL,
    entities TEXT NOT NULL CHECK (json_valid(entities)),
    fields TEXT NOT NULL CHECK (json_valid(fields)),
    content_key TEXT,
    supersedes TEXT,
    deleted INTEGER NOT NULL CHECK (deleted IN (0, 1)),
    erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1))
) STRICT;
CREATE INDEX proposed_recorded ON proposed (recorded_at);

CREATE TABLE simulated (
    seq INTEGER PRIMARY KEY,
    id TEXT NOT NULL CHECK (id <> ''),
    type TEXT NOT NULL,
    at INTEGER NOT NULL,
    recorded_at INTEGER NOT NULL,
    entities TEXT NOT NULL CHECK (json_valid(entities)),
    fields TEXT NOT NULL CHECK (json_valid(fields)),
    content_key TEXT,
    supersedes TEXT,
    deleted INTEGER NOT NULL CHECK (deleted IN (0, 1)),
    erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1))
) STRICT;
CREATE INDEX simulated_recorded ON simulated (recorded_at);

-- Cursors and watermarks: each save is kept, so a read at a cut sees the watermarks of
-- that time. A cursor is written in the same transaction as the records it covers.

CREATE TABLE cursors (
    seq INTEGER PRIMARY KEY,
    source TEXT NOT NULL CHECK (source <> ''),
    position TEXT NOT NULL,
    watermark INTEGER NOT NULL,
    recorded_at INTEGER NOT NULL
) STRICT;
CREATE INDEX cursors_source ON cursors (source, recorded_at);

-- The latest cursor of each source: where to continue, and how far it has been read.
CREATE VIEW watermarks AS
    SELECT c.source, c.position, c.watermark, c.recorded_at
    FROM cursors c
    WHERE c.seq = (SELECT max(seq) FROM cursors d WHERE d.source = c.source);

-- The ledger: four tables in one order (`seq` is shared), each row filed under the
-- digest of its forecast's set-up key.

CREATE TABLE forecasts (
    seq INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE CHECK (id <> ''),
    setup TEXT NOT NULL,
    template TEXT NOT NULL,
    subject TEXT,
    origin TEXT NOT NULL,
    committed_at INTEGER NOT NULL,
    question TEXT NOT NULL CHECK (json_valid(question)),
    frame TEXT NOT NULL CHECK (json_valid(frame)),
    distribution TEXT NOT NULL CHECK (json_valid(distribution)),
    erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1))
) STRICT;
CREATE INDEX forecasts_setup ON forecasts (setup);
CREATE INDEX forecasts_subject ON forecasts (subject);

CREATE TABLE resolutions (
    seq INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE CHECK (id <> ''),
    forecast TEXT NOT NULL REFERENCES forecasts (id),
    setup TEXT NOT NULL,
    found TEXT NOT NULL CHECK (json_valid(found)),
    settled_by TEXT NOT NULL CHECK (json_valid(settled_by)),
    cites TEXT NOT NULL CHECK (json_valid(cites)),
    as_of INTEGER NOT NULL,
    recorded_at INTEGER NOT NULL,
    erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1))
) STRICT;
CREATE INDEX resolutions_setup ON resolutions (setup);
CREATE INDEX resolutions_forecast ON resolutions (forecast);

CREATE TABLE corrections (
    seq INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE CHECK (id <> ''),
    forecast TEXT NOT NULL REFERENCES forecasts (id),
    setup TEXT NOT NULL,
    replaces TEXT NOT NULL,
    found TEXT NOT NULL CHECK (json_valid(found)),
    settled_by TEXT NOT NULL CHECK (json_valid(settled_by)),
    cites TEXT NOT NULL CHECK (json_valid(cites)),
    as_of INTEGER NOT NULL,
    recorded_at INTEGER NOT NULL,
    erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1))
) STRICT;
CREATE INDEX corrections_setup ON corrections (setup);
CREATE INDEX corrections_forecast ON corrections (forecast);

CREATE TABLE scores (
    seq INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE CHECK (id <> ''),
    forecast TEXT NOT NULL REFERENCES forecasts (id),
    of_row TEXT NOT NULL,
    rule TEXT NOT NULL,
    value REAL NOT NULL,
    baselines TEXT NOT NULL CHECK (json_valid(baselines)),
    setup TEXT NOT NULL,
    recorded_at INTEGER NOT NULL,
    erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1))
) STRICT;
CREATE INDEX scores_setup ON scores (setup);
CREATE INDEX scores_forecast ON scores (forecast);

-- Belief versions.

CREATE TABLE beliefs (
    seq INTEGER PRIMARY KEY,
    id TEXT NOT NULL CHECK (id <> ''),
    version INTEGER NOT NULL,
    about TEXT,
    target TEXT NOT NULL,
    estimate TEXT NOT NULL CHECK (json_valid(estimate)),
    spread REAL,
    confidence REAL NOT NULL,
    grounding TEXT NOT NULL,
    state TEXT NOT NULL,
    evidence TEXT NOT NULL CHECK (json_valid(evidence)),
    valid_from INTEGER NOT NULL,
    valid_until INTEGER,
    recorded_at INTEGER NOT NULL,
    rolls_back INTEGER,
    erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1)),
    UNIQUE (id, version)
) STRICT;
CREATE INDEX beliefs_about ON beliefs (about);

-- Runs: one seeded play-through of a choice under a frame. A run reads every observed
-- record dated before `as_of` and stored by `cut`. Erasure may only take its subject
-- and choice and mark it not replayable.

CREATE TABLE runs (
    seq INTEGER PRIMARY KEY,
    frame TEXT NOT NULL CHECK (json_valid(frame)),
    run INTEGER NOT NULL,
    as_of INTEGER NOT NULL,
    cut INTEGER NOT NULL,
    subject TEXT,
    choice TEXT CHECK (choice IS NULL OR json_valid(choice)),
    replayable INTEGER NOT NULL DEFAULT 1 CHECK (replayable IN (0, 1)),
    recorded_at INTEGER NOT NULL
) STRICT;
CREATE INDEX runs_subject ON runs (subject);

-- Kinds and entities: the inputs the typed kind tables are built from. A kind's
-- versions are kept; an entity is restated in place, its version counting the changes.

CREATE TABLE kinds (
    seq INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    version INTEGER NOT NULL,
    definition TEXT NOT NULL CHECK (json_valid(definition)),
    recorded_at INTEGER NOT NULL,
    UNIQUE (kind, version)
) STRICT;

CREATE TABLE entities (
    seq INTEGER PRIMARY KEY,
    id TEXT UNIQUE,
    kind TEXT NOT NULL,
    version INTEGER NOT NULL,
    keys TEXT NOT NULL CHECK (json_valid(keys)),
    stated TEXT NOT NULL CHECK (json_valid(stated)),
    recorded_at INTEGER NOT NULL,
    erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1))
) STRICT;

-- Copies of content beside the rows: the full-text index over current records (a
-- projection), embeddings, and raw files kept in blobs/ by hash.

CREATE VIRTUAL TABLE search USING fts5 (text);

CREATE TABLE vectors (
    seq INTEGER PRIMARY KEY,
    record INTEGER NOT NULL REFERENCES observed (seq),
    model TEXT NOT NULL,
    dims INTEGER NOT NULL,
    embedding BLOB,
    UNIQUE (record, model)
) STRICT;

CREATE TABLE blobs (
    hash TEXT PRIMARY KEY CHECK (length(hash) = 64),
    size INTEGER NOT NULL,
    erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1))
) STRICT;

CREATE TABLE attachments (
    seq INTEGER PRIMARY KEY,
    record INTEGER NOT NULL REFERENCES observed (seq),
    blob TEXT NOT NULL REFERENCES blobs (hash),
    UNIQUE (record, blob)
) STRICT;
CREATE INDEX attachments_blob ON attachments (blob);

-- Jobs (design §08 "Simulation job" and "Scheduled job"): a run set or a scheduled
-- task, with a state per seed and its tries, the budget reserved and spent, the last run
-- and the catch-up policy. The schedule holds when each scheduled job is next due.

CREATE TABLE jobs (
    id TEXT PRIMARY KEY CHECK (id <> ''),
    kind TEXT NOT NULL CHECK (kind IN ('run_set', 'scheduled')),
    state TEXT NOT NULL
        CHECK (state IN ('queued', 'waiting', 'running', 'done', 'failed', 'paused')),
    subject TEXT,
    input TEXT CHECK (input IS NULL OR json_valid(input)),
    budget_reserved REAL NOT NULL DEFAULT 0 CHECK (budget_reserved >= 0),
    budget_spent REAL NOT NULL DEFAULT 0 CHECK (budget_spent >= 0),
    created_at INTEGER NOT NULL,
    last_run_at INTEGER,
    catch_up TEXT NOT NULL DEFAULT 'once' CHECK (catch_up IN ('once', 'skip'))
) STRICT;
CREATE INDEX jobs_subject ON jobs (subject);

CREATE TABLE job_seeds (
    job TEXT NOT NULL REFERENCES jobs (id),
    seed INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('queued', 'running', 'done', 'failed')),
    tries INTEGER NOT NULL DEFAULT 0 CHECK (tries >= 0),
    PRIMARY KEY (job, seed)
) STRICT;

CREATE TABLE schedule (
    name TEXT PRIMARY KEY CHECK (name <> ''),
    every INTEGER NOT NULL CHECK (every > 0),
    next_due INTEGER NOT NULL,
    last_run_at INTEGER,
    state TEXT NOT NULL DEFAULT 'waiting'
        CHECK (state IN ('waiting', 'running', 'done', 'paused')),
    fails INTEGER NOT NULL DEFAULT 0 CHECK (fails >= 0),
    catch_up TEXT NOT NULL DEFAULT 'once' CHECK (catch_up IN ('once', 'skip'))
) STRICT;

-- Append-only, except erasure. One pair of triggers per log table.

CREATE TRIGGER observed_append_only BEFORE UPDATE ON observed
WHEN NOT (OLD.erased = 0 AND NEW.erased = 1
    AND NEW.seq = OLD.seq AND NEW.id = OLD.id AND NEW.type = OLD.type
    AND NEW.at = OLD.at AND NEW.recorded_at = OLD.recorded_at
    AND NEW.supersedes IS OLD.supersedes AND NEW.deleted = OLD.deleted
    AND NEW.entities = '[]' AND NEW.fields = '{}' AND NEW.content_key IS NULL)
BEGIN SELECT RAISE(ABORT, 'observed rows are append-only: the one change allowed is erasure, which removes the content and keeps the row'); END;
CREATE TRIGGER observed_never_deleted BEFORE DELETE ON observed
BEGIN SELECT RAISE(ABORT, 'observed rows are never deleted: erasure removes the content and keeps the row'); END;

CREATE TRIGGER proposed_append_only BEFORE UPDATE ON proposed
WHEN NOT (OLD.erased = 0 AND NEW.erased = 1
    AND NEW.seq = OLD.seq AND NEW.id = OLD.id AND NEW.type = OLD.type
    AND NEW.at = OLD.at AND NEW.recorded_at = OLD.recorded_at
    AND NEW.supersedes IS OLD.supersedes AND NEW.deleted = OLD.deleted
    AND NEW.entities = '[]' AND NEW.fields = '{}' AND NEW.content_key IS NULL)
BEGIN SELECT RAISE(ABORT, 'proposed rows are append-only: the one change allowed is erasure, which removes the content and keeps the row'); END;
CREATE TRIGGER proposed_never_deleted BEFORE DELETE ON proposed
BEGIN SELECT RAISE(ABORT, 'proposed rows are never deleted: erasure removes the content and keeps the row'); END;

CREATE TRIGGER simulated_append_only BEFORE UPDATE ON simulated
WHEN NOT (OLD.erased = 0 AND NEW.erased = 1
    AND NEW.seq = OLD.seq AND NEW.id = OLD.id AND NEW.type = OLD.type
    AND NEW.at = OLD.at AND NEW.recorded_at = OLD.recorded_at
    AND NEW.supersedes IS OLD.supersedes AND NEW.deleted = OLD.deleted
    AND NEW.entities = '[]' AND NEW.fields = '{}' AND NEW.content_key IS NULL)
BEGIN SELECT RAISE(ABORT, 'simulated rows are append-only: the one change allowed is erasure, which removes the content and keeps the row'); END;
CREATE TRIGGER simulated_never_deleted BEFORE DELETE ON simulated
BEGIN SELECT RAISE(ABORT, 'simulated rows are never deleted: erasure removes the content and keeps the row'); END;

CREATE TRIGGER cursors_append_only BEFORE UPDATE ON cursors
BEGIN SELECT RAISE(ABORT, 'cursors are append-only: a new position is a new row'); END;
CREATE TRIGGER cursors_never_deleted BEFORE DELETE ON cursors
BEGIN SELECT RAISE(ABORT, 'cursors are never deleted'); END;

CREATE TRIGGER forecasts_append_only BEFORE UPDATE ON forecasts
WHEN NOT (OLD.erased = 0 AND NEW.erased = 1 AND NEW.subject IS NULL
    AND NEW.seq = OLD.seq AND NEW.id = OLD.id AND NEW.setup = OLD.setup
    AND NEW.template = OLD.template AND NEW.origin = OLD.origin
    AND NEW.committed_at = OLD.committed_at AND NEW.question = OLD.question
    AND NEW.frame = OLD.frame AND NEW.distribution = OLD.distribution)
BEGIN SELECT RAISE(ABORT, 'forecasts are append-only: the one change allowed is erasure, which removes the subject and keeps the row'); END;
CREATE TRIGGER forecasts_never_deleted BEFORE DELETE ON forecasts
BEGIN SELECT RAISE(ABORT, 'forecasts are never deleted: erasure removes the content and keeps the row'); END;

CREATE TRIGGER resolutions_append_only BEFORE UPDATE ON resolutions
WHEN NOT (OLD.erased = 0 AND NEW.erased = 1
    AND (NEW.found = OLD.found OR NEW.found = '{"value":""}')
    AND NEW.seq = OLD.seq AND NEW.id = OLD.id AND NEW.forecast = OLD.forecast
    AND NEW.setup = OLD.setup AND NEW.settled_by = OLD.settled_by
    AND NEW.cites = OLD.cites AND NEW.as_of = OLD.as_of
    AND NEW.recorded_at = OLD.recorded_at)
BEGIN SELECT RAISE(ABORT, 'resolutions are append-only: the one change allowed is erasure, which removes text and keeps the row'); END;
CREATE TRIGGER resolutions_never_deleted BEFORE DELETE ON resolutions
BEGIN SELECT RAISE(ABORT, 'resolutions are never deleted: erasure removes the content and keeps the row'); END;

CREATE TRIGGER corrections_append_only BEFORE UPDATE ON corrections
WHEN NOT (OLD.erased = 0 AND NEW.erased = 1
    AND (NEW.found = OLD.found OR NEW.found = '{"value":""}')
    AND NEW.seq = OLD.seq AND NEW.id = OLD.id AND NEW.forecast = OLD.forecast
    AND NEW.setup = OLD.setup AND NEW.replaces = OLD.replaces
    AND NEW.settled_by = OLD.settled_by AND NEW.cites = OLD.cites
    AND NEW.as_of = OLD.as_of AND NEW.recorded_at = OLD.recorded_at)
BEGIN SELECT RAISE(ABORT, 'corrections are append-only: the one change allowed is erasure, which removes text and keeps the row'); END;
CREATE TRIGGER corrections_never_deleted BEFORE DELETE ON corrections
BEGIN SELECT RAISE(ABORT, 'corrections are never deleted: erasure removes the content and keeps the row'); END;

CREATE TRIGGER scores_append_only BEFORE UPDATE ON scores
WHEN NOT (OLD.erased = 0 AND NEW.erased = 1
    AND NEW.seq = OLD.seq AND NEW.id = OLD.id AND NEW.forecast = OLD.forecast
    AND NEW.of_row = OLD.of_row AND NEW.rule = OLD.rule AND NEW.value = OLD.value
    AND NEW.baselines = OLD.baselines AND NEW.setup = OLD.setup
    AND NEW.recorded_at = OLD.recorded_at)
BEGIN SELECT RAISE(ABORT, 'scores are append-only: erasure marks a score and keeps its numbers'); END;
CREATE TRIGGER scores_never_deleted BEFORE DELETE ON scores
BEGIN SELECT RAISE(ABORT, 'scores are never deleted: erasure marks a score and keeps its numbers'); END;

CREATE TRIGGER beliefs_append_only BEFORE UPDATE ON beliefs
WHEN NOT (OLD.erased = 0 AND NEW.erased = 1 AND NEW.about IS NULL
    AND (NEW.estimate = OLD.estimate OR NEW.estimate = '""')
    AND NEW.seq = OLD.seq AND NEW.id = OLD.id AND NEW.version = OLD.version
    AND NEW.target = OLD.target AND NEW.spread IS OLD.spread
    AND NEW.confidence = OLD.confidence AND NEW.grounding = OLD.grounding
    AND NEW.state = OLD.state AND NEW.evidence = OLD.evidence
    AND NEW.valid_from = OLD.valid_from AND NEW.valid_until IS OLD.valid_until
    AND NEW.recorded_at = OLD.recorded_at AND NEW.rolls_back IS OLD.rolls_back)
BEGIN SELECT RAISE(ABORT, 'belief versions are append-only: the one change allowed is erasure, which removes the content and keeps the row'); END;
CREATE TRIGGER beliefs_never_deleted BEFORE DELETE ON beliefs
BEGIN SELECT RAISE(ABORT, 'belief versions are never deleted: erasure removes the content and keeps the row'); END;

CREATE TRIGGER runs_append_only BEFORE UPDATE ON runs
WHEN NOT (NEW.seq = OLD.seq AND NEW.frame = OLD.frame AND NEW.run = OLD.run
    AND NEW.as_of = OLD.as_of AND NEW.cut = OLD.cut
    AND NEW.recorded_at = OLD.recorded_at
    AND (NEW.subject IS OLD.subject OR NEW.subject IS NULL)
    AND (NEW.choice IS OLD.choice OR NEW.choice IS NULL)
    AND NEW.replayable <= OLD.replayable)
BEGIN SELECT RAISE(ABORT, 'runs are append-only: erasure may only take their content and mark them not replayable'); END;
CREATE TRIGGER runs_never_deleted BEFORE DELETE ON runs
BEGIN SELECT RAISE(ABORT, 'runs are never deleted: erasure marks them not replayable'); END;
