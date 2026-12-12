-- Migration 2. STRICT ANY preserves binary64 scores as REAL and exact
-- pinball losses as JSON text. SQLite must never apply numeric affinity to them.
CREATE TABLE scores_v2 (
    seq INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE CHECK (id <> ''),
    forecast TEXT NOT NULL REFERENCES forecasts (id),
    of_row TEXT NOT NULL,
    rule TEXT NOT NULL,
    value ANY NOT NULL CHECK (
        typeof(value) = 'real' OR
        (typeof(value) = 'text' AND rule = 'pinball' AND json_valid(value)
         AND json_type(value, '$.amount') IS 'text' AND json_type(value, '$.unit') IS 'text')
    ),
    baselines TEXT NOT NULL CHECK (json_valid(baselines)),
    setup TEXT NOT NULL,
    recorded_at INTEGER NOT NULL,
    erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1))
) STRICT;
INSERT INTO scores_v2 SELECT * FROM scores;
DROP TABLE scores;
ALTER TABLE scores_v2 RENAME TO scores;
CREATE INDEX scores_setup ON scores (setup);
CREATE INDEX scores_forecast ON scores (forecast);

CREATE TRIGGER scores_append_only BEFORE UPDATE ON scores
WHEN NOT (OLD.erased = 0 AND NEW.erased = 1
    AND NEW.seq = OLD.seq AND NEW.id = OLD.id AND NEW.forecast = OLD.forecast
    AND NEW.of_row = OLD.of_row AND NEW.rule = OLD.rule AND NEW.value = OLD.value
    AND NEW.baselines = OLD.baselines AND NEW.setup = OLD.setup
    AND NEW.recorded_at = OLD.recorded_at)
BEGIN SELECT RAISE(ABORT, 'scores are append-only: erasure marks a score and keeps its numbers'); END;
CREATE TRIGGER scores_never_deleted BEFORE DELETE ON scores
BEGIN SELECT RAISE(ABORT, 'scores are never deleted: erasure marks a score and keeps its numbers'); END;
