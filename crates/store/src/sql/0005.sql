-- Migration 5: the pack install record (design §04 "Pack install", §08 lifecycle card;
-- issue 63, with #36). One row per pack, by its name. A pack in packs/ with no row is
-- installed. Uninstalling archives it: archived_at is set once and kept, the pack's
-- schema stays loaded so its entities are read and its open forecasts settle, and the
-- scoring loop opens nothing new from it. Package 3.6 (#36) adds the rest of the
-- record: content hash, kernel range, badges and code permission.

CREATE TABLE IF NOT EXISTS pack_installs (
    pack TEXT PRIMARY KEY CHECK (pack <> ''),
    archived_at INTEGER
) STRICT;
