//! The journal of the cleanup: what was moved to the trash, removed for good or put back.
//!
//! Core only keeps these rows. The crate `reclaimfs-cleanup` writes one before it touches an item, and
//! changes its state afterwards.
//!
//! Each run notes the computer and user that it was made by. A database in a portable folder goes from
//! computer to computer, and two of them can have the same paths and volumes, so there the note is the
//! only thing that tells their items apart.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use super::{Store, StoreError, database};

/// Identifies one run in the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
pub struct RunId(pub i64);

/// Identifies one item of one run in the journal. People type these numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
pub struct ItemId(pub i64);

/// What a run does with its items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Action {
    /// Moves them to the trash.
    Trash,
    /// Removes them from the trash for good.
    Purge,
    /// Moves them from the trash back to where they were.
    Restore,
}

/// How far an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ItemState {
    /// The user agreed, and nothing has happened yet.
    Approved,
    /// It is being moved or removed. After a crash nobody knows how far that went.
    Started,
    /// It is carried out, checked and safely on the disk.
    Done,
    /// A check failed, so it was not touched.
    Skipped,
    /// It was not carried out, or a purge only partly.
    Failed,
    /// After a crash it was found at neither place.
    Lost,
}

/// One approved plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// Identifies it.
    pub id: RunId,
    /// What it does with its items.
    pub action: Action,
    /// The digest of the plan that was approved.
    pub plan_digest: [u8; 32],
    /// When the user agreed, in Unix seconds.
    pub approved_at: i64,
    /// When it ended. `None` while it runs, and if it was interrupted.
    pub finished_at: Option<i64>,
    /// What the filesystem should get back. `None` if that is unknown.
    pub expected_bytes: Option<u64>,
    /// By how much the free space has grown.
    pub measured_bytes: Option<u64>,
}

/// One item of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Identifies it.
    pub id: ItemId,
    /// The run that it is part of.
    pub run: RunId,
    /// What that run does.
    pub action: Action,
    /// How far it is.
    pub state: ItemState,
    /// What it was when it entered the journal.
    pub entry: NewItem,
    /// Where it is in the trash. Known once it has a name there.
    pub trash_path: Option<PathBuf>,
    /// Why it was skipped or failed, as a sentence.
    pub detail: Option<String>,
    /// When its state last changed, in Unix seconds.
    pub changed_at: i64,
    /// Whether another computer or user made the run, as far as a database in a portable folder can
    /// tell. Nothing about the disks here says anything about such an item.
    pub is_from_elsewhere: bool,
}

/// What a new row says about an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    /// For a purge or a restore: the row that moved it to the trash.
    pub origin: Option<ItemId>,
    /// What it is, for people, such as `npm packages`.
    pub what: String,
    /// Where it was. For a restore, where it goes.
    pub path: PathBuf,
    /// For a duplicate: the copy that stays.
    pub stays: Option<PathBuf>,
    /// The filesystem that it is on, see [`volumes::lasting_key`](crate::volumes::lasting_key).
    pub volume_key: String,
    /// Its inode number there. Moving it does not change that.
    pub inode: u64,
    /// The fingerprint of everything in it.
    pub fingerprint: [u8; 32],
    /// Disk space in use.
    pub allocated_bytes: u64,
}

impl Store {
    /// Writes a run and all of its items as approved, in one transaction that survives a power failure.
    ///
    /// # Errors
    ///
    /// Returns an error if the database cannot be written. Then nothing may be touched.
    pub fn begin_run(
        &mut self,
        action: Action,
        plan_digest: [u8; 32],
        expected_bytes: Option<u64>,
        items: &[NewItem],
        now: i64,
    ) -> Result<(RunId, Vec<ItemId>), StoreError> {
        let mut write = || -> rusqlite::Result<(RunId, Vec<ItemId>)> {
            write_durably(&self.connection)?;
            let transaction = self.connection.transaction()?;
            transaction.execute(
                "INSERT INTO cleanup_run (action, plan_digest, approved_at, expected_bytes, computer)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    action_name(action),
                    plan_digest,
                    now,
                    expected_bytes.map(u64::cast_signed),
                    self.computer,
                ],
            )?;
            let run = transaction.last_insert_rowid();
            let mut ids = Vec::with_capacity(items.len());
            {
                let mut statement = transaction.prepare(
                    "INSERT INTO cleanup_item (run_id, origin_id, state, what, path, stays,
                         volume_key, inode, fingerprint, allocated_bytes, changed_at)
                     VALUES (?1, ?2, 'approved', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                )?;
                for item in items {
                    statement.execute(params![
                        run,
                        item.origin.map(|origin| origin.0),
                        item.what,
                        bytes(&item.path),
                        item.stays.as_deref().map(bytes),
                        item.volume_key,
                        item.inode.cast_signed(),
                        item.fingerprint,
                        item.allocated_bytes.cast_signed(),
                        now,
                    ])?;
                    ids.push(ItemId(transaction.last_insert_rowid()));
                }
            }
            transaction.commit()?;
            Ok((RunId(run), ids))
        };
        write().map_err(|error| database::failed("write to", &self.path, &error))
    }

    /// Changes the state of an item, in a way that survives a power failure. `trash_path` stays as it
    /// is if there is none here.
    ///
    /// The only changes are `approved` to `skipped` or `started`, `started` to `done`, `failed`, `lost`
    /// or `skipped`, and `started` again with another trash path, because a name can be taken.
    ///
    /// # Errors
    ///
    /// Returns an error for any other change, for an item that is not there, and if the database cannot
    /// be written.
    pub fn set_item_state(
        &mut self,
        item: ItemId,
        state: ItemState,
        trash_path: Option<&Path>,
        detail: Option<&str>,
        now: i64,
    ) -> Result<(), StoreError> {
        // One statement, so that no other connection can change the row between the check and it.
        let write = || {
            write_durably(&self.connection)?;
            self.connection.execute(
                "UPDATE cleanup_item SET state = ?2, trash_path = coalesce(?3, trash_path),
                     detail = ?4, changed_at = ?5
                 WHERE id = ?1 AND CASE state
                     WHEN 'approved' THEN ?2 IN ('skipped', 'started')
                     WHEN 'started' THEN ?2 IN ('done', 'failed', 'lost')
                         OR ?2 = 'skipped'
                         OR (?2 = 'started' AND ?3 IS NOT NULL AND ?3 IS NOT trash_path)
                     ELSE 0 END",
                params![
                    item.0,
                    state_name(state),
                    trash_path.map(bytes),
                    detail,
                    now
                ],
            )
        };
        match write() {
            Ok(0) => Err(StoreError::Database {
                action: "write to",
                path: self.path.clone(),
                reason: format!(
                    "the journal does not allow item {} to become {}",
                    item.0,
                    state_name(state)
                ),
            }),
            Ok(_) => Ok(()),
            Err(error) => Err(database::failed("write to", &self.path, &error)),
        }
    }

    /// Notes that a run has ended, and by how much the free space has grown.
    ///
    /// # Errors
    ///
    /// Returns an error if the database cannot be written.
    pub fn finish_run(
        &mut self,
        run: RunId,
        measured_bytes: Option<u64>,
        now: i64,
    ) -> Result<(), StoreError> {
        write_durably(&self.connection)
            .and_then(|()| {
                self.connection.execute(
                    "UPDATE cleanup_run SET finished_at = ?2, measured_bytes = ?3 WHERE id = ?1",
                    params![run.0, now, measured_bytes.map(u64::cast_signed)],
                )
            })
            .map(drop)
            .map_err(|error| database::failed("write to", &self.path, &error))
    }

    /// All runs, the last one first.
    ///
    /// # Errors
    ///
    /// Returns an error if the database cannot be read.
    pub fn runs(&self) -> Result<Vec<Run>, StoreError> {
        let read = || {
            self.connection
                .prepare(
                    "SELECT id, action, plan_digest, approved_at, finished_at, expected_bytes,
                         measured_bytes FROM cleanup_run ORDER BY id DESC",
                )?
                .query_map([], run_of)?
                .collect::<Result<_, _>>()
        };
        read().map_err(|error| database::failed("read", &self.path, &error))
    }

    /// All items of all runs, in the order in which they entered the journal.
    ///
    /// # Errors
    ///
    /// Returns an error if the database cannot be read.
    pub fn journal(&self) -> Result<Vec<Item>, StoreError> {
        let read = || {
            self.connection
                .prepare(&format!("{SELECT_ITEMS} ORDER BY cleanup_item.id"))?
                .query_map([], |row| self.item_of(row))?
                .collect::<Result<_, _>>()
        };
        read().map_err(|error| database::failed("read", &self.path, &error))
    }

    /// What later runs did with a moved item: its purges and restores, in the order in which they
    /// entered the journal.
    ///
    /// # Errors
    ///
    /// Returns an error if the database cannot be read.
    pub fn journal_items_from(&self, origin: ItemId) -> Result<Vec<Item>, StoreError> {
        let read = || {
            self.connection
                .prepare(&format!(
                    "{SELECT_ITEMS} WHERE origin_id = ?1 ORDER BY cleanup_item.id"
                ))?
                .query_map([origin.0], |row| self.item_of(row))?
                .collect::<Result<_, _>>()
        };
        read().map_err(|error| database::failed("read", &self.path, &error))
    }

    /// One item.
    ///
    /// # Errors
    ///
    /// Returns an error if the database cannot be read.
    pub fn journal_item(&self, item: ItemId) -> Result<Option<Item>, StoreError> {
        let read = || {
            self.connection
                .prepare(&format!("{SELECT_ITEMS} WHERE cleanup_item.id = ?1"))?
                .query_row([item.0], |row| self.item_of(row))
                .optional()
        };
        read().map_err(|error| database::failed("read", &self.path, &error))
    }

    /// Notes what is in an item, in a way that survives a power failure. It replaces an earlier note.
    /// `item` is the row that moved it to the trash.
    ///
    /// # Errors
    ///
    /// Returns an error if the database cannot be written. Then nothing may be removed.
    pub fn remember_contents(&mut self, item: ItemId, entries: &[u8]) -> Result<(), StoreError> {
        write_durably(&self.connection)
            .and_then(|()| {
                self.connection.execute(
                    "INSERT OR REPLACE INTO cleanup_contents (item_id, entries) VALUES (?1, ?2)",
                    params![item.0, entries],
                )
            })
            .map(drop)
            .map_err(|error| database::failed("write to", &self.path, &error))
    }

    /// What [`Store::remember_contents`] has noted, if it did.
    ///
    /// # Errors
    ///
    /// Returns an error if the database cannot be read.
    pub fn contents(&self, item: ItemId) -> Result<Option<Vec<u8>>, StoreError> {
        self.connection
            .query_row(
                "SELECT entries FROM cleanup_contents WHERE item_id = ?1",
                [item.0],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| database::failed("read", &self.path, &error))
    }

    /// Removes the note, once there is nothing left that it could be needed for.
    ///
    /// # Errors
    ///
    /// Returns an error if the database cannot be written.
    pub fn forget_contents(&mut self, item: ItemId) -> Result<(), StoreError> {
        self.connection
            .execute("DELETE FROM cleanup_contents WHERE item_id = ?1", [item.0])
            .map(drop)
            .map_err(|error| database::failed("write to", &self.path, &error))
    }
}

impl Store {
    /// A row of [`SELECT_ITEMS`], with what only this database knows.
    fn item_of(&self, row: &Row<'_>) -> rusqlite::Result<Item> {
        let mut item = item_of(row)?;
        // Without a note, the run is older than the notes and was made here.
        let made_by: Option<[u8; 32]> = row.get(15)?;
        item.is_from_elsewhere =
            self.is_portable && made_by.is_some_and(|made_by| made_by != self.computer);
        Ok(item)
    }
}

/// Makes every later commit of this connection wait until the log is on the disk. With less, `SQLite`
/// keeps a database in WAL mode whole, but a power failure can take back the last rows, and a row of
/// the journal has to be there before anything happens (S9).
///
/// <https://sqlite.org/pragma.html#pragma_synchronous>: with `FULL` in WAL mode, the log is synced
/// after each commit. The setting belongs to the connection and stays until it is closed. It cannot be
/// changed inside a transaction, so this comes before one.
fn write_durably(connection: &Connection) -> rusqlite::Result<()> {
    connection.pragma_update(None, "synchronous", "FULL")
}

const SELECT_ITEMS: &str =
    "SELECT cleanup_item.id, run_id, action, state, origin_id, what, path, stays,
         volume_key, inode, fingerprint, allocated_bytes, trash_path, detail, changed_at, computer
     FROM cleanup_item JOIN cleanup_run ON cleanup_run.id = run_id";

fn run_of(row: &Row<'_>) -> rusqlite::Result<Run> {
    Ok(Run {
        id: RunId(row.get(0)?),
        action: named(row, 1, action_from)?,
        plan_digest: row.get(2)?,
        approved_at: row.get(3)?,
        finished_at: row.get(4)?,
        expected_bytes: row.get::<_, Option<i64>>(5)?.map(i64::cast_unsigned),
        measured_bytes: row.get::<_, Option<i64>>(6)?.map(i64::cast_unsigned),
    })
}

fn item_of(row: &Row<'_>) -> rusqlite::Result<Item> {
    let path = |column| -> rusqlite::Result<Option<PathBuf>> {
        Ok(row
            .get::<_, Option<Vec<u8>>>(column)?
            .map(|bytes| PathBuf::from(OsString::from_vec(bytes))))
    };
    Ok(Item {
        id: ItemId(row.get(0)?),
        run: RunId(row.get(1)?),
        action: named(row, 2, action_from)?,
        state: named(row, 3, state_from)?,
        entry: NewItem {
            origin: row.get::<_, Option<i64>>(4)?.map(ItemId),
            what: row.get(5)?,
            path: path(6)?.unwrap_or_default(),
            stays: path(7)?,
            volume_key: row.get(8)?,
            inode: row.get::<_, i64>(9)?.cast_unsigned(),
            fingerprint: row.get(10)?,
            allocated_bytes: row.get::<_, i64>(11)?.cast_unsigned(),
        },
        trash_path: path(12)?,
        detail: row.get(13)?,
        changed_at: row.get(14)?,
        is_from_elsewhere: false,
    })
}

fn bytes(path: &Path) -> &[u8] {
    path.as_os_str().as_bytes()
}

/// Reads a column that holds one of a few names.
fn named<T>(row: &Row<'_>, column: usize, from: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    let name: String = row.get(column)?;
    from(&name).ok_or_else(|| {
        let reason = format!("unknown name {name}").into();
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, reason)
    })
}

fn action_name(action: Action) -> &'static str {
    match action {
        Action::Trash => "trash",
        Action::Purge => "purge",
        Action::Restore => "restore",
    }
}

fn action_from(name: &str) -> Option<Action> {
    [Action::Trash, Action::Purge, Action::Restore]
        .into_iter()
        .find(|&action| action_name(action) == name)
}

fn state_name(state: ItemState) -> &'static str {
    match state {
        ItemState::Approved => "approved",
        ItemState::Started => "started",
        ItemState::Done => "done",
        ItemState::Skipped => "skipped",
        ItemState::Failed => "failed",
        ItemState::Lost => "lost",
    }
}

fn state_from(name: &str) -> Option<ItemState> {
    [
        ItemState::Approved,
        ItemState::Started,
        ItemState::Done,
        ItemState::Skipped,
        ItemState::Failed,
        ItemState::Lost,
    ]
    .into_iter()
    .find(|&state| state_name(state) == name)
}
