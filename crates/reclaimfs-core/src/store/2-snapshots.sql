-- What earlier scans found.
--
-- A series is made of the scans that can be compared with each other: those of one folder on one
-- filesystem that left out the same things. left_out is a hash of what that was.
CREATE TABLE series (
    id         INTEGER PRIMARY KEY,
    volume_key TEXT    NOT NULL,
    root_id    INTEGER NOT NULL REFERENCES path (id),
    left_out   BLOB    NOT NULL CHECK (length(left_out) = 32),
    UNIQUE (volume_key, root_id, left_out)
) STRICT;

-- People type the ids, so the id of a removed snapshot is never given to another one.
CREATE TABLE snapshot (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    series_id        INTEGER NOT NULL REFERENCES series (id),
    taken_at         INTEGER NOT NULL,       -- Unix seconds
    allocated_bytes  INTEGER NOT NULL,
    file_count       INTEGER NOT NULL,
    directory_count  INTEGER NOT NULL,
    unreadable_count INTEGER NOT NULL,
    volume_total     INTEGER,                -- NULL in all four if the filesystem did not say
    volume_used      INTEGER,
    volume_available INTEGER,
    volume_reserved  INTEGER,
    entry_count      INTEGER NOT NULL,       -- rows below, to know its size without counting them
    pinned           INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1))
) STRICT;
CREATE INDEX snapshot_series ON snapshot (series_id, taken_at);

-- Paths repeat in every snapshot, so each one is stored once. A directory always has a lower id than
-- what is in it.
CREATE TABLE path (
    id        INTEGER PRIMARY KEY,
    parent_id INTEGER REFERENCES path (id),  -- NULL for a scanned folder
    name      BLOB NOT NULL                  -- of a scanned folder the whole path
) STRICT;
-- Two indexes, because SQLite treats NULLs as different from each other.
CREATE UNIQUE INDEX path_child ON path (parent_id, name) WHERE parent_id IS NOT NULL;
CREATE UNIQUE INDEX path_root  ON path (name)            WHERE parent_id IS NULL;

CREATE TABLE snapshot_directory (
    snapshot_id     INTEGER NOT NULL REFERENCES snapshot (id) ON DELETE CASCADE,
    path_id         INTEGER NOT NULL REFERENCES path (id),
    allocated_bytes INTEGER NOT NULL,        -- including everything below
    file_count      INTEGER NOT NULL,
    complete        INTEGER NOT NULL CHECK (complete IN (0, 1)),
    PRIMARY KEY (snapshot_id, path_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX snapshot_directory_path ON snapshot_directory (path_id);

-- inode is unsigned and stored bit for bit, as in file_hash.
CREATE TABLE snapshot_file (
    snapshot_id     INTEGER NOT NULL REFERENCES snapshot (id) ON DELETE CASCADE,
    path_id         INTEGER NOT NULL REFERENCES path (id),
    allocated_bytes INTEGER NOT NULL,
    modified        INTEGER NOT NULL,        -- Unix seconds
    inode           INTEGER NOT NULL,
    PRIMARY KEY (snapshot_id, path_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX snapshot_file_path ON snapshot_file (path_id);
