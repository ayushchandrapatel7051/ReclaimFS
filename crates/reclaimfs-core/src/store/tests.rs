use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use rusqlite::OpenFlags;

use super::*;
use crate::snapshots::{Details, Record, SeriesKey, Snapshot, SnapshotId};
use crate::volumes::Capacity;

mod journal;
mod snapshots;
use snapshots::{save, series, small_tree};

/// A directory of its own for one test, removed when the test ends.
struct Directory(PathBuf);

impl Directory {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("reclaimfs-store-{}-{number}", std::process::id());
        let path = env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }

    fn database(&self) -> PathBuf {
        self.0.join("data/reclaimfs.db")
    }

    fn open(&self) -> Store {
        Store::open(&self.database()).unwrap()
    }

    /// A file in place of the database, with these bytes.
    #[expect(
        clippy::disallowed_methods,
        reason = "creates a file in the directory of this test"
    )]
    fn with_file(&self, bytes: &[u8]) -> PathBuf {
        fs::create_dir_all(self.database().parent().unwrap()).unwrap();
        let mut file: File = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(self.database())
            .unwrap();
        file.write_all(bytes).unwrap();
        self.database()
    }

    /// Names in the directory of the database.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.0.join("data"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Directory {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the directory of this test"
    )]
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A second connection, as of another program.
#[expect(
    clippy::disallowed_methods,
    reason = "opens a database in the directory of this test"
)]
fn raw(path: &Path) -> Connection {
    Connection::open_with_flags(path, OpenFlags::default()).unwrap()
}

fn number(connection: &Connection, sql: &str) -> i64 {
    connection.query_row(sql, [], |row| row.get(0)).unwrap()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[expect(
    clippy::disallowed_methods,
    reason = "changes the mode of a directory of this test"
)]
fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// A time long after the files below changed.
const NOW: i64 = 2_000_000_000;

fn state(inode: u64) -> FileState {
    FileState {
        inode,
        length: 10_000,
        modified_ns: 5,
        changed_ns: 7,
    }
}

fn read_of(byte: u8) -> Digests {
    Digests {
        ends: [byte; 32],
        whole: Some([byte.wrapping_add(1); 32]),
    }
}

/// What is known of each of the files.
fn known(store: &Store, volume: &str, files: &[FileState]) -> Vec<Option<Digests>> {
    let mut known = vec![None; files.len()];
    store
        .digests(volume, files, |position, digests| {
            assert!(known[position].replace(digests).is_none());
        })
        .unwrap();
    known
}

#[test]
fn a_new_database_is_only_for_its_user_and_set_up_as_documented() {
    let directory = Directory::new();
    let store = directory.open();

    let data = directory.0.join("data");
    assert_eq!(mode(&data), 0o700);
    for name in directory.names() {
        assert_eq!(mode(&data.join(&name)), 0o600, "{name}");
    }
    let connection = &store.connection;
    for (pragma, expected) in [
        ("application_id", 1_380_340_529),
        ("user_version", VERSION),
        ("auto_vacuum", 2),
        ("foreign_keys", 1),
        ("busy_timeout", 5000),
    ] {
        let found = number(connection, &format!("PRAGMA {pragma}"));
        assert_eq!(found, expected, "{pragma}");
    }
    let journal: String = connection
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal, "wal");
}

#[test]
fn what_was_remembered_is_there_after_opening_again() {
    let directory = Directory::new();
    let files = [state(1), state(2)];
    let second = Digests {
        ends: [9; 32],
        whole: None,
    };
    directory
        .open()
        .remember("uuid:a", &[(files[0], read_of(1)), (files[1], second)], NOW)
        .unwrap();

    let store = directory.open();
    let expected = [Some(read_of(1)), Some(second)];
    assert_eq!(known(&store, "uuid:a", &files), expected);
    assert_eq!(known(&store, "uuid:b", &files), [None, None]);
}

#[test]
fn existing_modes_stay() {
    let directory = Directory::new();
    drop(directory.open());
    set_mode(&directory.0.join("data"), 0o750);
    set_mode(&directory.database(), 0o640);

    drop(directory.open());
    assert_eq!(mode(&directory.0.join("data")), 0o750);
    assert_eq!(mode(&directory.database()), 0o640);
}

#[test]
fn only_a_file_in_the_same_state_counts() {
    let directory = Directory::new();
    let mut store = directory.open();
    let file = state(1);
    store
        .remember("uuid:a", &[(file, read_of(1))], NOW)
        .unwrap();

    let others = [
        ("inode", FileState { inode: 2, ..file }),
        ("length", FileState { length: 1, ..file }),
        (
            "modified",
            FileState {
                modified_ns: 6,
                ..file
            },
        ),
        (
            "changed",
            FileState {
                changed_ns: 8,
                ..file
            },
        ),
    ];
    for (what, other) in others {
        assert_eq!(known(&store, "uuid:a", &[other]), [None], "{what}");
    }
}

#[test]
fn files_come_in_any_order_and_with_any_number() {
    let directory = Directory::new();
    let mut store = directory.open();
    let large = FileState {
        length: u64::MAX,
        ..state(u64::MAX)
    };
    store
        .remember(
            "uuid:a",
            &[
                (state(30), read_of(3)),
                (large, read_of(4)),
                (state(10), read_of(1)),
                (state(20), read_of(2)),
            ],
            NOW,
        )
        .unwrap();

    let asked = [large, state(20), state(15), state(10), state(20)];
    let expected = [
        Some(read_of(4)),
        Some(read_of(2)),
        None,
        Some(read_of(1)),
        Some(read_of(2)),
    ];
    assert_eq!(known(&store, "uuid:a", &asked), expected);
    assert_eq!(known(&store, "uuid:a", &[]), []);
}

#[test]
fn a_new_state_takes_the_place_of_the_old_one() {
    let directory = Directory::new();
    let mut store = directory.open();
    let newer = FileState {
        changed_ns: 8,
        ..state(1)
    };
    store
        .remember("uuid:a", &[(state(1), read_of(1))], NOW)
        .unwrap();
    store
        .remember("uuid:a", &[(newer, read_of(2))], NOW)
        .unwrap();

    let found = known(&store, "uuid:a", &[state(1), newer]);
    assert_eq!(found, [None, Some(read_of(2))]);
    assert_eq!(
        number(&store.connection, "SELECT count(*) FROM file_hash"),
        1
    );
}

#[test]
fn a_file_that_just_changed_is_not_remembered() {
    let directory = Directory::new();
    let mut store = directory.open();
    let changed = |inode, seconds_ago: i64| FileState {
        changed_ns: (NOW - seconds_ago) * 1_000_000_000,
        ..state(inode)
    };
    let files = [
        changed(1, 60),
        changed(2, 59),
        changed(3, 0),
        changed(4, -100),
    ];
    let read: Vec<_> = files.iter().map(|file| (*file, read_of(1))).collect();
    store.remember("uuid:a", &read, NOW).unwrap();

    let found = known(&store, "uuid:a", &files);
    assert_eq!(found, [Some(read_of(1)), None, None, None]);
}

#[test]
fn rows_that_no_search_needs_go_and_give_their_space_back() {
    let directory = Directory::new();
    let day = 24 * 60 * 60;
    let today = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .cast_signed();
    let old: Vec<_> = (0..5000).map(|inode| (state(inode), read_of(1))).collect();
    let needed = (state(10_000), read_of(2));
    let mut store = directory.open();
    store.remember("uuid:a", &old, today - 100 * day).unwrap();
    store
        .remember("uuid:a", &[needed], today - 100 * day)
        .unwrap();
    drop(store);

    // A search needs one of them.
    let mut store = directory.open();
    assert_eq!(known(&store, "uuid:a", &[needed.0]), [Some(needed.1)]);
    let pages = number(&store.connection, "PRAGMA page_count");
    store.remember("uuid:a", &[], today).unwrap();

    let connection = &store.connection;
    assert_eq!(number(connection, "SELECT count(*) FROM file_hash"), 1);
    assert_eq!(number(connection, "PRAGMA freelist_count"), 0);
    assert!(number(connection, "PRAGMA page_count") < pages / 2);
}

#[test]
fn the_date_of_a_needed_row_is_written_again_only_after_a_while() {
    let directory = Directory::new();
    let mut store = directory.open();
    let today = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .cast_signed();
    let day = 24 * 60 * 60;
    for (inode, age) in [(1, 6), (2, 8)] {
        store
            .remember("uuid:a", &[(state(inode), read_of(1))], today - age * day)
            .unwrap();
    }

    known(&store, "uuid:a", &[state(1), state(2)]);

    let date = |inode| {
        let sql = format!("SELECT checked_at FROM file_hash WHERE inode = {inode}");
        number(&store.connection, &sql)
    };
    assert_eq!(date(1), today - 6 * day);
    assert!(date(2) >= today);
}

#[test]
fn what_is_not_ours_stays_byte_for_byte() {
    let other = |setup: &str| {
        let directory = Directory::new();
        fs::create_dir(directory.0.join("data")).unwrap();
        raw(&directory.database()).execute_batch(setup).unwrap();
        directory
    };
    let file = |bytes: &[u8]| {
        let directory = Directory::new();
        directory.with_file(bytes);
        directory
    };
    let ours = "PRAGMA application_id = 1380340529; CREATE TABLE t (x);";
    let cases = [
        ("a text", file(&[b'x'; 5000]), "is not a database"),
        ("one byte", file(b"x"), "is not a database"),
        (
            "another program",
            other("CREATE TABLE t (x);"),
            "of another program",
        ),
        (
            "another program in WAL mode",
            other("PRAGMA journal_mode = WAL; PRAGMA application_id = 5; CREATE TABLE t (x);"),
            "of another program",
        ),
        (
            "only the id of another program",
            other("PRAGMA application_id = 12345;"),
            "of another program",
        ),
        (
            "only a version of another program",
            other("PRAGMA user_version = 3;"),
            "of another program",
        ),
        (
            "a newer version",
            other(&format!("{ours} PRAGMA user_version = {};", VERSION + 1)),
            "by a newer version",
        ),
    ];
    for (what, directory, message) in cases {
        let before = fs::read(directory.database()).unwrap();
        let error = Store::open(&directory.database()).unwrap_err().to_string();
        assert!(error.contains(message), "{what}: {error}");
        assert!(!error.contains('\n'), "{what}: {error}");
        assert_eq!(fs::read(directory.database()).unwrap(), before, "{what}");
    }
}

#[test]
fn an_empty_file_becomes_the_database() {
    let directory = Directory::new();
    directory.with_file(b"");
    let store = directory.open();
    assert_eq!(number(&store.connection, "PRAGMA auto_vacuum"), 2);
}

#[test]
fn a_link_at_the_place_of_the_database_is_not_followed() {
    for target_exists in [true, false] {
        let directory = Directory::new();
        let target = directory.0.join("target");
        if target_exists {
            File::create_new(&target).unwrap();
        }
        fs::create_dir(directory.0.join("data")).unwrap();
        symlink(&target, directory.database()).unwrap();

        let error = Store::open(&directory.database()).unwrap_err();
        assert!(matches!(error, StoreError::NotAFile { .. }), "{error}");
        assert_eq!(
            fs::metadata(&target).map(|file| file.len()).ok(),
            target_exists.then_some(0)
        );
    }
}

#[test]
fn a_link_on_the_way_to_the_database_is_fine() {
    let directory = Directory::new();
    fs::create_dir(directory.0.join("real")).unwrap();
    symlink(directory.0.join("real"), directory.0.join("data")).unwrap();
    directory.open();
    assert!(directory.0.join("real/reclaimfs.db").is_file());
}

#[test]
fn a_path_need_not_be_text() {
    let directory = Directory::new();
    let path = directory.0.join(OsStr::from_bytes(b"d\xff")).join("a.db");
    Store::open(&path).unwrap();
    assert!(path.is_file());
}

fn is_copy(name: &str) -> bool {
    Path::new(name).extension() == Some(OsStr::new("bak"))
}

/// The version after all migrations.
const VERSION: i64 = 5;

/// One more migration than there are, which needs the table of the first one.
const NEXT: &str = "ALTER TABLE file_hash ADD COLUMN more INTEGER;";

fn with_next(next: &'static str) -> Vec<&'static str> {
    let mut migrations = database::MIGRATIONS.to_vec();
    migrations.push(next);
    migrations
}

/// A database of version 1 with one hash in it.
fn version_1(directory: &Directory) {
    Store::open_with(&directory.database(), &database::MIGRATIONS[..1])
        .unwrap()
        .remember("uuid:a", &[(state(1), read_of(1))], NOW)
        .unwrap();
}

#[test]
fn a_database_is_copied_before_it_is_changed() {
    let directory = Directory::new();
    let path = directory.database();
    // A new database needs no copy.
    drop(Store::open_with(&path, &with_next(NEXT)).unwrap());
    assert!(!directory.names().iter().any(|name| is_copy(name)));

    let directory = Directory::new();
    let path = directory.database();
    directory
        .open()
        .remember("uuid:a", &[(state(1), read_of(1))], NOW)
        .unwrap();
    let store = Store::open_with(&path, &with_next(NEXT)).unwrap();
    assert_eq!(
        number(&store.connection, "PRAGMA user_version"),
        VERSION + 1
    );

    let copy = directory.0.join("data/reclaimfs.db.v5-1.bak");
    assert_eq!(mode(&copy), 0o600);
    let copy = raw(&copy);
    assert_eq!(number(&copy, "PRAGMA user_version"), VERSION);
    assert_eq!(number(&copy, "SELECT count(*) FROM file_hash"), 1);
}

#[test]
fn version_1_is_updated_keeps_its_hashes_and_takes_snapshots() {
    let directory = Directory::new();
    version_1(&directory);

    let mut store = directory.open();
    assert_eq!(number(&store.connection, "PRAGMA user_version"), VERSION);
    assert_eq!(known(&store, "uuid:a", &[state(1)]), [Some(read_of(1))]);
    // Only hashes were in it, which can be read again.
    assert!(!directory.names().iter().any(|name| is_copy(name)));
    let id = save(&mut store, &series("/data"), NOW, &small_tree());
    assert_eq!(store.records(id).unwrap().len(), small_tree().len());
}

#[test]
fn version_2_is_copied_keeps_its_snapshots_and_takes_a_journal() {
    let directory = Directory::new();
    let path = directory.database();
    let mut old = Store::open_with(&path, &database::MIGRATIONS[..2]).unwrap();
    let id = save(&mut old, &series("/data"), NOW, &small_tree());
    drop(old);

    let store = directory.open();
    assert_eq!(number(&store.connection, "PRAGMA user_version"), VERSION);
    assert_eq!(store.records(id).unwrap().len(), small_tree().len());
    assert_eq!(store.journal().unwrap(), []);
    // Nothing can make a snapshot again.
    let copy = raw(&directory.0.join("data/reclaimfs.db.v2-1.bak"));
    assert_eq!(number(&copy, "SELECT count(*) FROM snapshot"), 1);
}

#[test]
fn a_migration_that_fails_changes_nothing_and_no_copy_is_written_over() {
    let directory = Directory::new();
    let path = directory.database();
    drop(directory.open());
    let migrations = with_next("CREATE TABLE a (x); nonsense;");
    for _ in 0..2 {
        let error = Store::open_with(&path, &migrations)
            .unwrap_err()
            .to_string();
        assert!(error.starts_with("could not update "), "{error}");
        assert!(!error.contains('\n'), "{error}");
    }
    let copies = directory.names();
    let copies = copies.iter().filter(|name| is_copy(name));
    assert_eq!(copies.count(), 2);
    let store = directory.open();
    assert_eq!(number(&store.connection, "PRAGMA user_version"), VERSION);
    let tables = "SELECT count(*) FROM sqlite_schema WHERE name = 'a'";
    assert_eq!(number(&store.connection, tables), 0);
}

#[test]
fn many_can_create_the_database_at_the_same_moment() {
    for _ in 0..20 {
        let directory = Directory::new();
        let path = directory.database();
        thread::scope(|scope| {
            let openers: Vec<_> = (0..8).map(|_| scope.spawn(|| Store::open(&path))).collect();
            for opener in openers {
                let store = opener.join().unwrap().unwrap();
                assert_eq!(number(&store.connection, "PRAGMA user_version"), VERSION);
                assert_eq!(number(&store.connection, "PRAGMA auto_vacuum"), 2);
            }
        });
    }
}

#[test]
fn a_writer_waits_for_another_one_and_then_gives_up() {
    let directory = Directory::new();
    let mut store = directory.open();
    let other = raw(&directory.database());
    other.execute_batch("BEGIN IMMEDIATE").unwrap();

    let started = std::time::Instant::now();
    let error = store
        .remember("uuid:a", &[(state(1), read_of(1))], NOW)
        .unwrap_err()
        .to_string();
    assert!(started.elapsed().as_secs() >= 4, "{error}");
    assert!(error.starts_with("could not write to "), "{error}");

    // Reading goes on meanwhile.
    assert_eq!(known(&store, "uuid:a", &[state(1)]), [None]);
    other.execute_batch("COMMIT").unwrap();
    store
        .remember("uuid:a", &[(state(1), read_of(1))], NOW)
        .unwrap();
    assert_eq!(known(&store, "uuid:a", &[state(1)]), [Some(read_of(1))]);
}

#[test]
fn a_full_disk_is_an_error() {
    let directory = Directory::new();
    let mut store = directory.open();
    let pages = number(&store.connection, "PRAGMA page_count");
    // SQLite reports the same error as when the disk is full.
    let limit = format!("PRAGMA max_page_count = {pages}");
    number(&store.connection, &limit);
    let many: Vec<_> = (0..5000).map(|inode| (state(inode), read_of(1))).collect();

    let error = store
        .remember("uuid:a", &many, NOW)
        .unwrap_err()
        .to_string();
    assert!(error.ends_with("database or disk is full"), "{error}");
}

#[test]
fn a_read_only_directory_is_an_error() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    for exists in [false, true] {
        let directory = Directory::new();
        let data = directory.0.join("data");
        if exists {
            drop(directory.open());
        } else {
            fs::create_dir(&data).unwrap();
        }
        set_mode(&data, 0o500);
        let opened = Store::open(&directory.database());
        set_mode(&data, 0o700);
        let error = opened.unwrap_err().to_string();
        assert!(!error.contains('\n'), "{error}");
    }
}
