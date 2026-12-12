-- Preserve append-only provenance while redirecting a citation to its
-- individual evidence after the original archive is removed. Older readers
-- must not open a repaired database and silently follow the obsolete hash.
CREATE TABLE record_evidence (
    record INTEGER PRIMARY KEY REFERENCES observed (seq),
    hash TEXT NOT NULL REFERENCES blobs (hash),
    FOREIGN KEY (record, hash) REFERENCES attachments (record, blob)
) STRICT;
