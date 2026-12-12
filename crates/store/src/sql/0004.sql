-- Migration 4: relations (design §03 "Relation", §04; issue 63). A typed, dated link
-- from one stored entity to another, an input beside the entities it joins. A relation
-- is one row per type, ends and start; it is restated in place, its version counting
-- the changes, as an entity is. Erasing an entity at either end takes its id out of the
-- row and marks the row erased; the row stays. A copy marked older than it is, with
-- the table already there, keeps the table.

CREATE TABLE IF NOT EXISTS relations (
    seq INTEGER PRIMARY KEY,
    type TEXT NOT NULL,
    from_entity TEXT,
    to_entity TEXT,
    since INTEGER NOT NULL,
    until INTEGER,
    version INTEGER NOT NULL,
    recorded_at INTEGER NOT NULL,
    erased INTEGER NOT NULL DEFAULT 0 CHECK (erased IN (0, 1)),
    UNIQUE (type, from_entity, to_entity, since)
) STRICT;
