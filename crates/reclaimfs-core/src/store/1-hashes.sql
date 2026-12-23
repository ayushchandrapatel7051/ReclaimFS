-- What was read of files while looking for duplicates.
--
-- inode and size are unsigned 64-bit values and SQLite's integers are signed, so they are stored bit
-- for bit: a large one reads as a negative number here.
--
-- ends is the hash of the first and last blocks, whole the one of everything, which not every file
-- needs. With only the latter, files that their ends told apart would be read again in every search.
CREATE TABLE file_hash (
    volume_key TEXT    NOT NULL,
    inode      INTEGER NOT NULL,
    size       INTEGER NOT NULL,
    mtime_ns   INTEGER NOT NULL,
    ctime_ns   INTEGER NOT NULL,
    ends       BLOB    NOT NULL CHECK (length(ends) = 32),
    whole      BLOB    CHECK (whole IS NULL OR length(whole) = 32),
    checked_at INTEGER NOT NULL,
    PRIMARY KEY (volume_key, inode)
) STRICT, WITHOUT ROWID;
