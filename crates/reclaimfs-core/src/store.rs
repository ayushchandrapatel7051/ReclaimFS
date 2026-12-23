//! What `ReclaimFS` remembers from one run to the next, in a database of its own.
//!
//! This is what was read of files while looking for duplicates, without their names, and what earlier
//! scans found, with the names of large files and folders.

mod database;
pub mod journal;
mod retention;
mod snapshots;

pub(crate) use snapshots::Stored;

use std::env;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use thiserror::Error;

use crate::portable::{self, PortableError};

/// How long a row stays that no search has needed, in seconds.
const UNUSED_FOR: i64 = 90 * 24 * 60 * 60;

/// How old the date of a row that a search needs may get before it is written again, in seconds. Not at
/// once, so that a search that finds everything does not write every row.
const REFRESH_AFTER: i64 = 7 * 24 * 60 * 60;

/// How long ago a file has to have changed to be remembered, in seconds. A program that writes through
/// a memory map can change a file a while longer without its times showing it.
const SETTLED_AFTER: i64 = 60;

/// A BLAKE3 hash.
pub(crate) type Digest = [u8; 32];

/// One state of a file. As long as none of this changes, its content is the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileState {
    pub(crate) inode: u64,
    /// Length in bytes.
    pub(crate) length: u64,
    /// When the content last changed, in nanoseconds since 1970. Tools can set this to any time.
    pub(crate) modified_ns: i64,
    /// When anything about the file last changed. Only the kernel sets this.
    pub(crate) changed_ns: i64,
}

/// What was read of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Digests {
    /// Of its first and last blocks.
    pub(crate) ends: Digest,
    /// Of everything, if that was needed.
    pub(crate) whole: Option<Digest>,
}

/// The database. The command line tool and the desktop app share it, also at the same time.
#[derive(Debug)]
pub struct Store {
    connection: Connection,
    /// Of the database, for messages.
    path: PathBuf,
    /// The mark of this computer and user, see [`journal`].
    computer: [u8; 32],
    /// Whether the database is in a portable folder, which goes from computer to computer.
    is_portable: bool,
    /// Whether old rows were removed since it was opened.
    is_cleaned: bool,
}

/// Why the database cannot be used.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum StoreError {
    /// Neither `XDG_DATA_HOME` nor `HOME` says where it is.
    #[error("could not find the home directory")]
    NoHome,
    /// There is a folder `reclaimfs-data` next to the program that must not be used.
    #[error(transparent)]
    Portable(#[from] PortableError),
    /// The directory for it could not be created.
    #[error("could not create {}", path.display())]
    Directory {
        /// The directory.
        path: PathBuf,
        /// What the system reported.
        source: io::Error,
    },
    /// The file of the database could not be created or looked at.
    #[error("could not use {}: {reason}", one_line(&path.to_string_lossy()))]
    File {
        /// The file.
        path: PathBuf,
        /// What the system reported.
        reason: String,
    },
    /// A folder, a link or something else is where the database belongs.
    #[error(
        "{} is a link or not a file, so it was left as it is",
        one_line(&path.to_string_lossy())
    )]
    NotAFile {
        /// What is there.
        path: PathBuf,
    },
    /// The file is no database. It stays as it is.
    #[error("{} is not a database, so it was left as it is", one_line(&path.to_string_lossy()))]
    NotADatabase {
        /// The file.
        path: PathBuf,
    },
    /// The database belongs to another program. It stays as it is.
    #[error(
        "{} is a database of another program, so it was left as it is",
        one_line(&path.to_string_lossy())
    )]
    OtherDatabase {
        /// The file.
        path: PathBuf,
    },
    /// A newer version of `ReclaimFS` wrote the database. It stays as it is.
    #[error(
        "{} was written by a newer version of ReclaimFS, so it was left as it is",
        one_line(&path.to_string_lossy())
    )]
    Newer {
        /// The file.
        path: PathBuf,
    },
    /// `SQLite` reported an error.
    #[error("could not {action} {}: {reason}", one_line(&path.to_string_lossy()))]
    Database {
        /// What was being done.
        action: &'static str,
        /// The database.
        path: PathBuf,
        /// What `SQLite` reported, on one line.
        reason: String,
    },
}

/// The text with every run of spaces and line breaks as one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Store {
    /// Where the database of the user who runs this process is, whether it exists or not:
    /// `reclaimfs.db` in the [portable folder](crate::portable) if there is one. Otherwise
    /// `reclaimfs/reclaimfs.db` in `$XDG_DATA_HOME`, or in `~/.local/share` if that is not set to an
    /// absolute path.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::NoHome`] if the environment does not say where it is, and
    /// [`StoreError::Portable`] if the portable folder must not be used.
    pub fn path_of_current_user() -> Result<PathBuf, StoreError> {
        if let Some(folder) = portable::folder()? {
            return Ok(folder.join("reclaimfs.db"));
        }
        let absolute = |name| {
            env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        absolute("XDG_DATA_HOME")
            .or_else(|| Some(absolute("HOME")?.join(".local/share")))
            .map(|data| data.join("reclaimfs/reclaimfs.db"))
            .ok_or(StoreError::NoHome)
    }

    /// Opens the database at this path, and creates it if there is none.
    ///
    /// # Errors
    ///
    /// Returns an error if it cannot be opened or created, or if something else is there.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Self::open_with(path, database::MIGRATIONS)
    }

    /// The same with other migrations, for tests.
    fn open_with(path: &Path, migrations: &[&str]) -> Result<Self, StoreError> {
        let (connection, path) = database::open(path, migrations)?;
        let folder = path.parent().and_then(Path::file_name);
        Ok(Self {
            connection,
            computer: portable::computer(),
            is_portable: folder.is_some_and(|name| name == portable::FOLDER),
            path,
            is_cleaned: false,
        })
    }

    /// Looks up what was read of these files, in any order, and calls `found` with the position and the
    /// digests of each one that is still in the same state. `volume` is the filesystem that they are on,
    /// see [`volumes::key`](crate::volumes::key).
    pub(crate) fn digests(
        &self,
        volume: &str,
        files: &[FileState],
        mut found: impl FnMut(usize, Digests),
    ) -> Result<(), StoreError> {
        let inode = |position: usize| files[position].inode.cast_signed();
        // The files in the order of the database, so that one pass over its rows answers all of them.
        let mut order: Vec<usize> = (0..files.len()).collect();
        order.sort_unstable_by_key(|&position| inode(position));
        let (Some(&first), Some(&last)) = (order.first(), order.last()) else {
            return Ok(());
        };

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs().cast_signed());
        let outdated = now.saturating_sub(REFRESH_AFTER);
        let mut stale = Vec::new();

        let mut read = || -> rusqlite::Result<()> {
            let mut statement = self.connection.prepare(
                "SELECT inode, size, mtime_ns, ctime_ns, ends, whole, checked_at FROM file_hash
                 WHERE volume_key = ?1 AND inode BETWEEN ?2 AND ?3 ORDER BY inode",
            )?;
            let mut rows = statement.query(params![volume, inode(first), inode(last)])?;
            let mut wanted = order.iter().copied().peekable();
            while let Some(row) = rows.next()? {
                let known: i64 = row.get(0)?;
                while wanted
                    .next_if(|&position| inode(position) < known)
                    .is_some()
                {}
                while let Some(position) = wanted.next_if(|&position| inode(position) == known) {
                    let file = &files[position];
                    let is_same = row.get::<_, i64>(1)? == file.length.cast_signed()
                        && row.get::<_, i64>(2)? == file.modified_ns
                        && row.get::<_, i64>(3)? == file.changed_ns;
                    if !is_same {
                        continue;
                    }
                    let digests = Digests {
                        ends: row.get(4)?,
                        whole: row.get(5)?,
                    };
                    if row.get::<_, i64>(6)? < outdated {
                        stale.push(known);
                    }
                    found(position, digests);
                }
                if wanted.peek().is_none() {
                    break;
                }
            }
            Ok(())
        };
        read().map_err(|error| database::failed("read", &self.path, &error))?;

        if !stale.is_empty() {
            // What was read is right either way. At worst these rows are read from the files again
            // some day.
            let _ = self.refresh(volume, &stale, now);
        }
        Ok(())
    }

    /// Notes that these rows are still needed.
    fn refresh(&self, volume: &str, inodes: &[i64], now: i64) -> rusqlite::Result<()> {
        let transaction =
            Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
        {
            let mut statement = transaction.prepare(
                "UPDATE file_hash SET checked_at = ?3 WHERE volume_key = ?1 AND inode = ?2",
            )?;
            for inode in inodes {
                statement.execute(params![volume, inode, now])?;
            }
        }
        transaction.commit()
    }

    /// Remembers what was read of these files, in place of what was known of them. `now` is the
    /// present, in Unix seconds. Files that changed in the last minute are not remembered.
    pub(crate) fn remember(
        &mut self,
        volume: &str,
        files: &[(FileState, Digests)],
        now: i64,
    ) -> Result<(), StoreError> {
        let settled_ns = now
            .saturating_sub(SETTLED_AFTER)
            .saturating_mul(1_000_000_000);
        let write = || -> rusqlite::Result<()> {
            let transaction =
                Transaction::new_unchecked(&self.connection, TransactionBehavior::Immediate)?;
            {
                let mut statement = transaction.prepare(
                    "INSERT OR REPLACE INTO file_hash
                     (volume_key, inode, size, mtime_ns, ctime_ns, ends, whole, checked_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )?;
                for (file, digests) in files {
                    if file.changed_ns > settled_ns {
                        continue;
                    }
                    statement.execute(params![
                        volume,
                        file.inode.cast_signed(),
                        file.length.cast_signed(),
                        file.modified_ns,
                        file.changed_ns,
                        digests.ends,
                        digests.whole,
                        now,
                    ])?;
                }
            }
            transaction.commit()
        };
        write().map_err(|error| database::failed("write to", &self.path, &error))?;

        // Once is enough, and here the database is being written to anyway. A failure loses nothing:
        // the next run tries again.
        if !self.is_cleaned {
            self.is_cleaned = true;
            let _ = self.remove_unused(now);
        }
        Ok(())
    }

    /// Removes the rows that no search has needed for a long time and gives their space back.
    fn remove_unused(&self, now: i64) -> rusqlite::Result<()> {
        self.connection.execute(
            "DELETE FROM file_hash WHERE checked_at < ?1",
            [now.saturating_sub(UNUSED_FOR)],
        )?;
        self.give_back_space()
    }

    /// Makes the file of the database smaller by the pages that are not in use.
    fn give_back_space(&self) -> rusqlite::Result<()> {
        // It frees one page for each row that is asked for.
        let mut statement = self.connection.prepare("PRAGMA incremental_vacuum")?;
        let mut pages = statement.query([])?;
        while pages.next()?.is_some() {}
        Ok(())
    }
}

#[cfg(test)]
mod tests;
