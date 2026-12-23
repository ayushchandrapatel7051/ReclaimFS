//! The tables of the snapshots.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::hash::Hash;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, Row, Statement, Transaction, TransactionBehavior, params};

use super::retention::{self, Candidate, Weighed};
use super::{Store, StoreError, database};
use crate::snapshots::{Details, Record, SeriesKey, Snapshot, SnapshotId};
use crate::volumes::Capacity;

/// What [`snapshot`] reads.
const COLUMNS: &str =
    "snapshot.id, path.name, taken_at, allocated_bytes, file_count, directory_count,
    unreadable_count, volume_total, volume_used, volume_available, volume_reserved, pinned,
    volume_key, left_out
    FROM snapshot JOIN series ON series.id = series_id JOIN path ON path.id = root_id";

/// The most rows that all snapshots together may have.
const MAX_ENTRIES: u64 = 10_000_000;

/// An entry of a snapshot, with the id of its path.
pub(crate) type Stored = (i64, Record<i64, OsString>);

impl Store {
    /// Adds a snapshot and thins out the others. The first record is the scanned directory, and a
    /// directory comes before what is in it.
    pub(crate) fn save_snapshot<'a, Id: Hash + Eq>(
        &mut self,
        series: &SeriesKey,
        totals: &Snapshot,
        records: impl Iterator<Item = (Id, Record<Id, &'a OsStr>)>,
    ) -> Result<SnapshotId, StoreError> {
        self.save_within(MAX_ENTRIES, series, totals, records)
    }

    /// The same with another limit of rows, for tests.
    pub(super) fn save_within<'a, Id: Hash + Eq>(
        &mut self,
        max_entries: u64,
        series: &SeriesKey,
        totals: &Snapshot,
        records: impl Iterator<Item = (Id, Record<Id, &'a OsStr>)>,
    ) -> Result<SnapshotId, StoreError> {
        let write = || -> rusqlite::Result<SnapshotId> {
            let transaction =
                Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
            let id = insert(&transaction, series, totals, records)?;
            transaction.commit()?;
            Ok(id)
        };
        let id = write().map_err(|error| database::failed("write to", &self.path, &error))?;

        // The snapshot is saved. If this fails, the next one tries again.
        if self
            .thin_out(id, totals.taken_at, max_entries)
            .unwrap_or(false)
        {
            let _ = self.give_back_space();
        }
        Ok(id)
    }

    /// Removes the snapshots that are too many, and says whether there were any. `saved` stays.
    fn thin_out(&self, saved: SnapshotId, now: i64, max_entries: u64) -> rusqlite::Result<bool> {
        let transaction =
            Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        let all: Vec<Weighed> = transaction
            .prepare("SELECT series_id, id, taken_at, pinned, entry_count FROM snapshot")?
            .query_map([], |row| {
                Ok(Weighed {
                    series: row.get(0)?,
                    snapshot: Candidate {
                        id: row.get(1)?,
                        taken_at: row.get(2)?,
                        pinned: row.get(3)?,
                    },
                    entries: row.get::<_, i64>(4)?.cast_unsigned(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;

        let mut series: HashMap<i64, Vec<Candidate>> = HashMap::new();
        for snapshot in &all {
            series
                .entry(snapshot.series)
                .or_default()
                .push(snapshot.snapshot);
        }
        // `now` is when `saved` was taken, so that one is never outdated.
        let mut go: HashSet<i64> = series
            .values()
            .flat_map(|series| retention::outdated(series, now))
            .collect();
        let left: Vec<Weighed> = all
            .into_iter()
            .filter(|snapshot| !go.contains(&snapshot.snapshot.id))
            .collect();
        go.extend(retention::over_limit(&left, saved.0, max_entries));
        if go.is_empty() {
            return Ok(false);
        }

        {
            let mut remove = transaction.prepare("DELETE FROM snapshot WHERE id = ?1")?;
            for id in go {
                remove.execute([id])?;
            }
        }
        remove_unused_paths(&transaction)?;
        transaction.commit()?;
        Ok(true)
    }

    /// All snapshots, or those of one directory, newest first.
    pub(crate) fn snapshots(&self, root: Option<&Path>) -> Result<Vec<Snapshot>, StoreError> {
        let read = || -> rusqlite::Result<Vec<Snapshot>> {
            self.connection
                .prepare(&format!(
                    "SELECT {COLUMNS} WHERE ?1 IS NULL OR path.name = ?1
                     ORDER BY taken_at DESC, snapshot.id DESC"
                ))?
                .query_map([root.map(|root| root.as_os_str().as_bytes())], |row| {
                    snapshot(row).map(|(snapshot, _)| snapshot)
                })?
                .collect()
        };
        read().map_err(|error| database::failed("read", &self.path, &error))
    }

    /// The snapshots of one series, newest first.
    pub(crate) fn snapshots_of_series(
        &self,
        series: &SeriesKey,
    ) -> Result<Vec<Snapshot>, StoreError> {
        let read = || -> rusqlite::Result<Vec<Snapshot>> {
            self.connection
                .prepare(&format!(
                    "SELECT {COLUMNS} WHERE volume_key = ?1 AND path.name = ?2 AND left_out = ?3
                     ORDER BY taken_at DESC, snapshot.id DESC"
                ))?
                .query_map(
                    params![
                        series.volume,
                        series.root.as_os_str().as_bytes(),
                        series.left_out
                    ],
                    |row| snapshot(row).map(|(snapshot, _)| snapshot),
                )?
                .collect()
        };
        read().map_err(|error| database::failed("read", &self.path, &error))
    }

    /// One snapshot and its series.
    pub(crate) fn snapshot(
        &self,
        id: SnapshotId,
    ) -> Result<Option<(Snapshot, SeriesKey)>, StoreError> {
        self.connection
            .query_row(
                &format!("SELECT {COLUMNS} WHERE snapshot.id = ?1"),
                [id.0],
                snapshot,
            )
            .optional()
            .map_err(|error| database::failed("read", &self.path, &error))
    }

    /// One snapshot, its series and what it holds. All of it is read at one moment, so that a snapshot
    /// that another process removes meanwhile is there completely or not at all.
    pub(crate) fn snapshot_with_records(
        &self,
        id: SnapshotId,
    ) -> Result<Option<(Snapshot, SeriesKey, Vec<Stored>)>, StoreError> {
        // Nothing is written, so it ends by being dropped.
        let _moment = self
            .connection
            .unchecked_transaction()
            .map_err(|error| database::failed("read", &self.path, &error))?;
        self.snapshot(id)?
            .map(|(snapshot, series)| Ok((snapshot, series, self.records(id)?)))
            .transpose()
    }

    /// What a snapshot holds, by the ids of the paths. A directory comes before what is in it.
    pub(super) fn records(&self, id: SnapshotId) -> Result<Vec<Stored>, StoreError> {
        // Ordered by the id of the path: a new path gets a higher id than all that there are, its
        // directory among them, also after others were removed.
        let read = || -> rusqlite::Result<Vec<_>> {
            self.connection
                .prepare(
                    "SELECT path_id, parent_id, name, allocated_bytes, file_count, complete,
                         NULL, NULL
                     FROM snapshot_directory JOIN path ON path.id = path_id WHERE snapshot_id = ?1
                     UNION ALL
                     SELECT path_id, parent_id, name, allocated_bytes, NULL, NULL, modified, inode
                     FROM snapshot_file JOIN path ON path.id = path_id WHERE snapshot_id = ?1
                     ORDER BY 1",
                )?
                .query_map([id.0], |row| {
                    let details = match row.get::<_, Option<u32>>(4)? {
                        Some(file_count) => Details::Directory {
                            file_count,
                            complete: row.get(5)?,
                        },
                        None => Details::File {
                            modified: row.get(6)?,
                            inode: row.get::<_, i64>(7)?.cast_unsigned(),
                        },
                    };
                    let record = Record {
                        parent: row.get(1)?,
                        name: OsString::from_vec(row.get(2)?),
                        allocated_bytes: row.get::<_, i64>(3)?.cast_unsigned(),
                        details,
                    };
                    Ok((row.get(0)?, record))
                })?
                .collect()
        };
        read().map_err(|error| database::failed("read", &self.path, &error))
    }

    /// Returns whether there is such a snapshot.
    pub(crate) fn set_pinned(&mut self, id: SnapshotId, pinned: bool) -> Result<bool, StoreError> {
        self.connection
            .execute(
                "UPDATE snapshot SET pinned = ?2 WHERE id = ?1",
                params![id.0, pinned],
            )
            .map(|count| count > 0)
            .map_err(|error| database::failed("write to", &self.path, &error))
    }

    /// Returns whether there was such a snapshot.
    pub(crate) fn remove_snapshot(&mut self, id: SnapshotId) -> Result<bool, StoreError> {
        let count = self
            .connection
            .execute("DELETE FROM snapshot WHERE id = ?1", [id.0])
            .map_err(|error| database::failed("write to", &self.path, &error))?;
        if count == 0 {
            return Ok(false);
        }
        // It is removed. What stays behind if this fails goes another time.
        let clean_up = || -> rusqlite::Result<()> {
            let transaction =
                Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
            remove_unused_paths(&transaction)?;
            transaction.commit()?;
            self.give_back_space()
        };
        let _ = clean_up();
        Ok(true)
    }
}

/// Removes the series without a snapshot and the paths that nothing needs any more.
fn remove_unused_paths(transaction: &Transaction<'_>) -> rusqlite::Result<()> {
    transaction.execute(
        "DELETE FROM series WHERE NOT EXISTS (SELECT 1 FROM snapshot WHERE series_id = series.id)",
        [],
    )?;
    // Highest id first, so that what is in a directory comes before it and one pass is enough.
    let mut all = transaction.prepare(
        "SELECT id, parent_id,
             EXISTS (SELECT 1 FROM snapshot_directory WHERE path_id = path.id)
             OR EXISTS (SELECT 1 FROM snapshot_file WHERE path_id = path.id)
             OR id IN (SELECT root_id FROM series)
         FROM path ORDER BY id DESC",
    )?;
    let mut rows = all.query([])?;
    let mut parents_in_use = HashSet::new();
    let mut unused = Vec::new();
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        if parents_in_use.contains(&id) || row.get(2)? {
            parents_in_use.extend(row.get::<_, Option<i64>>(1)?);
        } else {
            unused.push(id);
        }
    }
    drop(rows);
    let mut remove = transaction.prepare("DELETE FROM path WHERE id = ?1")?;
    for id in unused {
        remove.execute([id])?;
    }
    Ok(())
}

fn insert<'a, Id: Hash + Eq>(
    transaction: &Transaction<'_>,
    series: &SeriesKey,
    totals: &Snapshot,
    records: impl Iterator<Item = (Id, Record<Id, &'a OsStr>)>,
) -> rusqlite::Result<SnapshotId> {
    let mut paths = Paths {
        find_root: transaction
            .prepare("SELECT id FROM path WHERE parent_id IS NULL AND name = ?1")?,
        find_child: transaction
            .prepare("SELECT id FROM path WHERE parent_id = ?1 AND name = ?2")?,
        add: transaction.prepare("INSERT INTO path (parent_id, name) VALUES (?1, ?2)")?,
    };
    let root_id = paths.id(None, series.root.as_os_str().as_bytes())?;
    transaction.execute(
        "INSERT OR IGNORE INTO series (volume_key, root_id, left_out) VALUES (?1, ?2, ?3)",
        params![series.volume, root_id, series.left_out],
    )?;
    let capacity = totals.volume;
    let bytes = |of: fn(&Capacity) -> u64| capacity.as_ref().map(|it| of(it).cast_signed());
    transaction.execute(
        "INSERT INTO snapshot (series_id, taken_at, allocated_bytes, file_count, directory_count,
             unreadable_count, volume_total, volume_used, volume_available, volume_reserved,
             entry_count, pinned)
         SELECT id, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0, ?13 FROM series
         WHERE volume_key = ?1 AND root_id = ?2 AND left_out = ?3",
        params![
            series.volume,
            root_id,
            series.left_out,
            totals.taken_at,
            totals.allocated_bytes.cast_signed(),
            totals.file_count,
            totals.directory_count,
            totals.unreadable_count,
            bytes(|it| it.total_bytes),
            bytes(|it| it.used_bytes),
            bytes(|it| it.available_bytes),
            bytes(|it| it.reserved_bytes),
            totals.pinned,
        ],
    )?;
    let snapshot_id = transaction.last_insert_rowid();

    let mut directory = transaction.prepare(
        "INSERT INTO snapshot_directory (snapshot_id, path_id, allocated_bytes, file_count, complete)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    let mut file = transaction.prepare(
        "INSERT INTO snapshot_file (snapshot_id, path_id, allocated_bytes, modified, inode)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    let mut ids: HashMap<Id, i64> = HashMap::new();
    let mut count = 0_i64;
    for (id, record) in records {
        let path = match record.parent {
            None => root_id,
            Some(parent) => {
                // Every directory around a recorded entry is at least as large and recorded as well.
                let Some(&parent) = ids.get(&parent) else {
                    continue;
                };
                paths.id(Some(parent), record.name.as_bytes())?
            }
        };
        let bytes = record.allocated_bytes.cast_signed();
        match record.details {
            Details::Directory {
                file_count,
                complete,
            } => {
                ids.insert(id, path);
                directory.execute(params![snapshot_id, path, bytes, file_count, complete])?;
            }
            Details::File { modified, inode } => {
                file.execute(params![
                    snapshot_id,
                    path,
                    bytes,
                    modified,
                    inode.cast_signed()
                ])?;
            }
        }
        count += 1;
    }
    transaction.execute(
        "UPDATE snapshot SET entry_count = ?2 WHERE id = ?1",
        params![snapshot_id, count],
    )?;
    Ok(SnapshotId(snapshot_id))
}

/// Looks up the ids of paths.
struct Paths<'a> {
    // Two, because SQLite uses the index of neither for a parent that may or may not be NULL.
    find_root: Statement<'a>,
    find_child: Statement<'a>,
    add: Statement<'a>,
}

impl Paths<'_> {
    /// The id of a path, which is stored if it is not known yet.
    fn id(&mut self, parent: Option<i64>, name: &[u8]) -> rusqlite::Result<i64> {
        let id = |row: &Row<'_>| row.get(0);
        let known = match parent {
            None => self.find_root.query_row([name], id),
            Some(parent) => self.find_child.query_row(params![parent, name], id),
        }
        .optional()?;
        match known {
            Some(id) => Ok(id),
            None => self.add.insert(params![parent, name]),
        }
    }
}

/// Reads the [`COLUMNS`].
fn snapshot(row: &Row<'_>) -> rusqlite::Result<(Snapshot, SeriesKey)> {
    let root = PathBuf::from(OsString::from_vec(row.get(1)?));
    let bytes = |column| -> rusqlite::Result<Option<u64>> {
        Ok(row.get::<_, Option<i64>>(column)?.map(i64::cast_unsigned))
    };
    let volume = match (bytes(7)?, bytes(8)?, bytes(9)?, bytes(10)?) {
        (Some(total_bytes), Some(used_bytes), Some(available_bytes), Some(reserved_bytes)) => {
            Some(Capacity {
                total_bytes,
                used_bytes,
                available_bytes,
                reserved_bytes,
            })
        }
        _ => None,
    };
    let snapshot = Snapshot {
        id: SnapshotId(row.get(0)?),
        root: root.clone(),
        taken_at: row.get(2)?,
        allocated_bytes: bytes(3)?.unwrap_or_default(),
        file_count: row.get(4)?,
        directory_count: row.get(5)?,
        unreadable_count: row.get(6)?,
        volume,
        pinned: row.get(11)?,
    };
    let series = SeriesKey {
        volume: row.get(12)?,
        root,
        left_out: row.get(13)?,
    };
    Ok((snapshot, series))
}
