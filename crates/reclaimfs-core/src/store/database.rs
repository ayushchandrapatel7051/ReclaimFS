//! Opens the file of the database and brings its tables up to date.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode, OpenFlags, Transaction, TransactionBehavior, ffi};

use super::{StoreError, one_line};

/// Marks a database as one of `ReclaimFS`: "RFS1".
const APPLICATION_ID: i64 = 1_380_340_529;

/// How long to wait while another process writes.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// The length of the header of a database. Nothing shorter is one, unless it is empty.
const HEADER_BYTES: u64 = 100;

/// Each takes the database to the next `user_version`, starting from 0. Never change one that was
/// released, add another one.
pub(super) const MIGRATIONS: &[&str] = &[
    include_str!("1-hashes.sql"),
    include_str!("2-snapshots.sql"),
    include_str!("3-cleanup.sql"),
    include_str!("4-computer.sql"),
    include_str!("5-removals.sql"),
];

/// Opens the database at `path` and returns it with the path that it was opened by.
pub(super) fn open(path: &Path, migrations: &[&str]) -> Result<(Connection, PathBuf), StoreError> {
    let path = place(path)?;
    // Looked at without the right to write first, so that what is not ours stays as it is.
    look_at(&path, migrations.len())?;

    let (connection, _) = connect(&path, Access::Write)?;
    let fail = |error| failed("open", &path, &error);
    connection.busy_timeout(BUSY_TIMEOUT).map_err(fail)?;
    connection
        .pragma_update(None, "foreign_keys", true)
        .map_err(fail)?;
    let header = patiently(|| Header::read(&connection)).map_err(fail)?;
    header.check(&path, migrations.len())?;
    if header.application_id != APPLICATION_ID {
        patiently(|| mark_as_ours(&connection)).map_err(fail)?;
    }
    patiently(|| connection.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(())))
        .map_err(fail)?;
    migrate(&connection, &path, migrations)?;
    Ok((connection, path))
}

/// Prepares an empty database, in one change: after a crash it is either still empty or marked, and
/// [`look_at`] can tell both from a database of another program.
pub(super) fn mark_as_ours(connection: &Connection) -> rusqlite::Result<()> {
    // Deferred, because an immediate one creates the first page, and auto_vacuum has to come before
    // that: once anything is written, SQLite ignores it.
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Deferred)?;
    transaction.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
    transaction.commit()
}

/// Creates the directory of the database if needed and returns the path of the database without
/// symlinks in its directory, which `SQLite` would refuse.
fn place(path: &Path) -> Result<PathBuf, StoreError> {
    let (Some(directory), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(StoreError::NotAFile {
            path: path.to_path_buf(),
        });
    };
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)
        .and_then(|()| fs::canonicalize(directory))
        .map(|directory| directory.join(name))
        .map_err(|source| StoreError::Directory {
            path: directory.to_path_buf(),
            source,
        })
}

/// Returns an error if something is there that must not be written to.
fn look_at(path: &Path, known_version: usize) -> Result<(), StoreError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(file_failed(path, &error)),
    };
    if !metadata.is_file() {
        return Err(StoreError::NotAFile {
            path: path.to_path_buf(),
        });
    }
    match metadata.len() {
        0 => Ok(()),
        // SQLite takes a file of one byte for an empty one and would write over it.
        length if length < HEADER_BYTES => Err(StoreError::NotADatabase {
            path: path.to_path_buf(),
        }),
        _ => {
            let (connection, _) = connect(path, Access::Read)?;
            let fail = |error| failed("open", path, &error);
            connection.busy_timeout(BUSY_TIMEOUT).map_err(fail)?;
            match patiently(|| Header::read(&connection)) {
                Ok(header) => header.check(path, known_version),
                // A crash while the database was made leaves a change that only a connection that may
                // write can take back. It is looked at again after that.
                Err(error)
                    if needs_rollback(&error)
                        && (is_marked_ours(path) || is_first_change(path)) =>
                {
                    Ok(())
                }
                Err(error) => Err(fail(error)),
            }
        }
    }
}

fn needs_rollback(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _)
            if failure.extended_code.get() == ffi::SQLITE_READONLY_ROLLBACK
    )
}

/// Whether the header of the file itself names `ReclaimFS`.
fn is_marked_ours(path: &Path) -> bool {
    // The header of SQLite has the application id here, see https://sqlite.org/fileformat.html.
    let mut header = [0; 72];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok()
        && i64::from(u32::from_be_bytes([
            header[68], header[69], header[70], header[71],
        ])) == APPLICATION_ID
}

/// Whether the change that a crash left open is the first one of the database. Taking it back leaves an
/// empty file, so nothing of another program can be in it.
fn is_first_change(path: &Path) -> bool {
    // The journal starts with these bytes, and has the number of pages that the database had before the
    // change at 16, see https://sqlite.org/fileformat.html#the_rollback_journal.
    const MAGIC: [u8; 8] = [0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7];
    let mut journal = OsString::from(path);
    journal.push("-journal");
    let mut header = [0; 20];
    File::open(journal)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok()
        && header.starts_with(&MAGIC)
        && header.ends_with(&[0; 4])
}

/// What says whose database it is.
struct Header {
    application_id: i64,
    version: i64,
    has_tables: bool,
}

impl Header {
    /// One statement, so that all of it is from the same moment.
    fn read(connection: &Connection) -> rusqlite::Result<Self> {
        connection.query_row(
            "SELECT application_id, user_version, EXISTS (SELECT 1 FROM sqlite_schema)
             FROM pragma_application_id, pragma_user_version",
            [],
            |row| {
                Ok(Self {
                    application_id: row.get(0)?,
                    version: row.get(1)?,
                    has_tables: row.get(2)?,
                })
            },
        )
    }

    /// Accepts a database of ours that this version understands, and one with nothing in it.
    fn check(&self, path: &Path, known_version: usize) -> Result<(), StoreError> {
        if self.application_id == APPLICATION_ID {
            check_version(self.version, path, known_version)
        } else if self.application_id == 0 && self.version == 0 && !self.has_tables {
            Ok(())
        } else {
            Err(StoreError::OtherDatabase {
                path: path.to_path_buf(),
            })
        }
    }
}

fn check_version(version: i64, path: &Path, known_version: usize) -> Result<(), StoreError> {
    if usize::try_from(version).is_ok_and(|version| version <= known_version) {
        Ok(())
    } else {
        Err(StoreError::Newer {
            path: path.to_path_buf(),
        })
    }
}

fn user_version(connection: &Connection) -> rusqlite::Result<i64> {
    connection.pragma_query_value(None, "user_version", |row| row.get(0))
}

/// Runs the migrations that the database has not seen, each in a transaction of its own.
fn migrate(connection: &Connection, path: &Path, migrations: &[&str]) -> Result<(), StoreError> {
    let fail = |error| failed("update", path, &error);
    let version = patiently(|| user_version(connection)).map_err(fail)?;
    check_version(version, path, migrations.len())?;
    let pending: Vec<_> = migrations
        .iter()
        .zip(1_i64..)
        .filter(|&(_, number)| number > version)
        .collect();
    // Version 1 holds only hashes, which can be read from the files again. A copy of it would only
    // take up space, and nobody would ever remove it.
    if version >= 2 && !pending.is_empty() {
        copy(connection, path, version)?;
    }
    for (sql, number) in pending {
        // Immediate, and the version read again: another process may have been faster.
        let transaction =
            Transaction::new_unchecked(connection, TransactionBehavior::Immediate).map_err(fail)?;
        let version = user_version(&transaction).map_err(fail)?;
        check_version(version, path, migrations.len())?;
        if version >= number {
            continue;
        }
        transaction
            .execute_batch(sql)
            .and_then(|()| transaction.pragma_update(None, "user_version", number))
            .and_then(|()| transaction.commit())
            .map_err(fail)?;
    }
    Ok(())
}

/// Keeps the database as it was before an update, next to it. An earlier copy is never written over.
fn copy(connection: &Connection, path: &Path, version: i64) -> Result<(), StoreError> {
    let mut attempt = 1_u32;
    let copy = loop {
        let mut name = OsString::from(path);
        name.push(format!(".v{version}-{attempt}.bak"));
        let name = PathBuf::from(name);
        // Created here, so that only the user can read it.
        let (_, is_new) = connect(&name, Access::Write)?;
        if is_new {
            break name;
        }
        attempt += 1;
    };
    // Bound as text with its bytes as they are, which need not be UTF-8.
    let target = ValueRef::Text(copy.as_os_str().as_bytes());
    connection
        .execute("VACUUM INTO ?1", [target])
        .map_err(|error| failed("make a copy of", path, &error))?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    Read,
    /// Creates the file, for the user only, if there is none.
    Write,
}

/// Opens a connection, and says whether the file was created for it.
#[expect(
    clippy::disallowed_methods,
    reason = "creates and opens the database of ReclaimFS, which is no data of the user"
)]
fn connect(path: &Path, access: Access) -> Result<(Connection, bool), StoreError> {
    let mut is_new = false;
    let rights = match access {
        Access::Read => OpenFlags::SQLITE_OPEN_READ_ONLY,
        Access::Write => {
            // SQLite would create it for others to read as well. Its other files take the mode of
            // this one.
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)
            {
                Ok(_) => is_new = true,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(file_failed(path, &error)),
            }
            OpenFlags::SQLITE_OPEN_READ_WRITE
        }
    };
    let flags = rights | OpenFlags::SQLITE_OPEN_NOFOLLOW | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let connection =
        Connection::open_with_flags(path, flags).map_err(|error| failed("open", path, &error))?;
    Ok((connection, is_new))
}

/// Tries again while another process is in the way. `SQLite` does not wait by itself where waiting
/// could block both of them, as when two processes create the database at the same moment.
fn patiently<T>(mut work: impl FnMut() -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    let started = Instant::now();
    loop {
        match work() {
            Err(error)
                if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && started.elapsed() < BUSY_TIMEOUT =>
            {
                thread::sleep(Duration::from_millis(10));
            }
            done => return done,
        }
    }
}

/// The error for something that `SQLite` could not do.
pub(super) fn failed(action: &'static str, path: &Path, error: &rusqlite::Error) -> StoreError {
    let path = path.to_path_buf();
    if error.sqlite_error_code() == Some(ErrorCode::NotADatabase) {
        return StoreError::NotADatabase { path };
    }
    StoreError::Database {
        action,
        path,
        reason: one_line(&error.to_string()),
    }
}

fn file_failed(path: &Path, error: &io::Error) -> StoreError {
    StoreError::File {
        path: path.to_path_buf(),
        reason: one_line(&error.to_string()),
    }
}
