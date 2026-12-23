-- What ReclaimFS has moved to the trash, removed for good or put back.
--
-- A row is written before anything happens to the item, so that after a crash it is known what was
-- under way. These rows are never removed.
CREATE TABLE cleanup_run (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    action         TEXT    NOT NULL CHECK (action IN ('trash', 'purge', 'restore')),
    plan_digest    BLOB    NOT NULL CHECK (length(plan_digest) = 32),
    approved_at    INTEGER NOT NULL,         -- Unix seconds
    finished_at    INTEGER,                  -- NULL while it runs, and if it was interrupted
    expected_bytes INTEGER,                  -- NULL means unknown
    measured_bytes INTEGER                   -- change in free space, once finished
) STRICT;

CREATE TABLE cleanup_item (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id          INTEGER NOT NULL REFERENCES cleanup_run (id),
    origin_id       INTEGER REFERENCES cleanup_item (id),  -- purge and restore: the row that moved it
    state           TEXT    NOT NULL CHECK (state IN
                        ('approved', 'started', 'done', 'skipped', 'failed', 'lost')),
    what            TEXT    NOT NULL,        -- for people, such as "npm packages"
    path            BLOB    NOT NULL,        -- where it was, or where a restore puts it
    trash_path      BLOB,                    -- where it is in the trash, known once it has a name there
    stays           BLOB,                    -- for a duplicate: the copy that was compared with it
    volume_key      TEXT    NOT NULL,
    inode           INTEGER NOT NULL,        -- unsigned 64-bit value stored bit for bit
    fingerprint     BLOB    NOT NULL CHECK (length(fingerprint) = 32),
    allocated_bytes INTEGER NOT NULL,
    detail          TEXT,                    -- why it was skipped or failed, as a sentence
    changed_at      INTEGER NOT NULL         -- Unix seconds
) STRICT;
CREATE INDEX cleanup_item_run    ON cleanup_item (run_id);
CREATE INDEX cleanup_item_origin ON cleanup_item (origin_id) WHERE origin_id IS NOT NULL;
CREATE INDEX cleanup_item_open   ON cleanup_item (id)        WHERE state IN ('approved', 'started');
