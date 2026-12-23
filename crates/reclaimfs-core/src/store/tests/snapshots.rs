use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use super::*;

const DAY: i64 = 24 * 60 * 60;
const MIB: u64 = 1024 * 1024;

/// Entries with their own numbers. A record names its directory by that number.
type Tree = Vec<(usize, Record<usize, OsString>)>;

/// Adds an entry below `parent` and returns its number.
fn add(tree: &mut Tree, parent: Option<usize>, name: &[u8], bytes: u64, details: Details) -> usize {
    let number = tree.len();
    let record = Record {
        parent,
        name: OsString::from_vec(name.to_vec()),
        allocated_bytes: bytes,
        details,
    };
    tree.push((number, record));
    number
}

const DIRECTORY: Details = Details::Directory {
    file_count: 1,
    complete: true,
};

fn file(inode: u64) -> Details {
    Details::File { modified: 5, inode }
}

/// `/data` with one directory and a file in it.
pub(super) fn small_tree() -> Tree {
    let mut tree = Tree::new();
    let root = add(&mut tree, None, b"/data", 50 * MIB, DIRECTORY);
    let project = add(&mut tree, Some(root), b"web-app", 40 * MIB, DIRECTORY);
    add(&mut tree, Some(project), b"bundle", 30 * MIB, file(1));
    tree
}

/// `/data` with these directories in it.
fn tree_of(names: &[&str]) -> Tree {
    let mut tree = Tree::new();
    let root = add(&mut tree, None, b"/data", 50 * MIB, DIRECTORY);
    for name in names {
        add(&mut tree, Some(root), name.as_bytes(), 2 * MIB, DIRECTORY);
    }
    tree
}

pub(super) fn series(root: &str) -> SeriesKey {
    SeriesKey {
        volume: "uuid:a".to_owned(),
        root: PathBuf::from(root),
        left_out: [0; 32],
    }
}

fn totals(series: &SeriesKey, taken_at: i64) -> Snapshot {
    Snapshot {
        id: SnapshotId(0),
        root: series.root.clone(),
        taken_at,
        allocated_bytes: 50 * MIB,
        file_count: 1,
        directory_count: 2,
        unreadable_count: 0,
        volume: None,
        pinned: false,
    }
}

fn borrowed(tree: &Tree) -> impl Iterator<Item = (usize, Record<usize, &OsStr>)> {
    tree.iter().map(|(number, record)| {
        let record = Record {
            parent: record.parent,
            name: record.name.as_os_str(),
            allocated_bytes: record.allocated_bytes,
            details: record.details,
        };
        (*number, record)
    })
}

pub(super) fn save(store: &mut Store, series: &SeriesKey, at: i64, tree: &Tree) -> SnapshotId {
    store
        .save_snapshot(series, &totals(series, at), borrowed(tree))
        .unwrap()
}

/// The names in a snapshot, and whether each one comes after its directory.
fn names(store: &Store, id: SnapshotId) -> Vec<OsString> {
    let mut seen = Vec::new();
    store
        .records(id)
        .unwrap()
        .into_iter()
        .map(|(path, record)| {
            if let Some(parent) = record.parent {
                assert!(seen.contains(&parent), "{:?}", record.name);
            }
            seen.push(path);
            record.name
        })
        .collect()
}

fn ids(store: &Store) -> Vec<i64> {
    let all = store.snapshots(None).unwrap();
    all.iter().map(|snapshot| snapshot.id.0).collect()
}

fn count(store: &Store, table: &str) -> i64 {
    number(&store.connection, &format!("SELECT count(*) FROM {table}"))
}

#[test]
fn what_is_saved_is_read_back_bit_for_bit() {
    let directory = Directory::new();
    let mut store = directory.open();
    let root = PathBuf::from(OsString::from_vec(b"/data/\xff".to_vec()));
    let key = SeriesKey {
        root: root.clone(),
        left_out: [7; 32],
        ..series("/data")
    };
    let mut tree = Tree::new();
    let top = add(&mut tree, None, b"/data/\xff", u64::MAX, DIRECTORY);
    let inode = (1 << 63) + 5;
    add(&mut tree, Some(top), b"model\xfe\n", 30 * MIB, file(inode));
    let id = save(&mut store, &key, NOW, &tree);

    let records: Vec<_> = store.records(id).unwrap();
    for ((_, found), (_, saved)) in records.iter().zip(&tree) {
        assert_eq!(found.name, saved.name);
        assert_eq!(found.allocated_bytes, saved.allocated_bytes);
        assert_eq!(found.details, saved.details);
    }
    assert_eq!(records.len(), 2);
    assert_eq!(records[1].1.parent, Some(records[0].0));
    let (snapshot, found) = store.snapshot(id).unwrap().unwrap();
    assert_eq!(found, key);
    assert_eq!(snapshot.root, root);
    assert_eq!(snapshot.volume, None);
    assert_eq!(store.snapshots(Some(&root)).unwrap(), [snapshot]);
}

#[test]
fn the_capacity_is_kept_if_it_was_known() {
    let directory = Directory::new();
    let mut store = directory.open();
    let key = series("/data");
    let capacity = Capacity {
        total_bytes: 100,
        used_bytes: 60,
        available_bytes: 30,
        reserved_bytes: 10,
    };
    let totals = Snapshot {
        volume: Some(capacity),
        ..totals(&key, NOW)
    };
    let id = store
        .save_snapshot(&key, &totals, borrowed(&small_tree()))
        .unwrap();
    assert_eq!(
        store.snapshot(id).unwrap().unwrap().0.volume,
        Some(capacity)
    );
}

#[test]
fn an_id_is_never_given_twice() {
    let directory = Directory::new();
    let mut store = directory.open();
    let first = save(&mut store, &series("/data"), NOW, &small_tree());
    assert!(store.remove_snapshot(first).unwrap());
    assert!(!store.remove_snapshot(first).unwrap());
    let second = save(&mut store, &series("/data"), NOW, &small_tree());
    assert!(second > first);
}

#[test]
fn snapshots_are_listed_newest_first() {
    let directory = Directory::new();
    let mut store = directory.open();
    let (data, other) = (series("/data"), series("/other"));
    let second = save(&mut store, &data, NOW + 2, &small_tree());
    let first = save(&mut store, &data, NOW + 1, &small_tree());
    let newest = save(&mut store, &other, NOW + 3, &tree_of(&[]));
    let ids_of = |all: Vec<Snapshot>| all.iter().map(|it| it.id).collect::<Vec<_>>();

    assert_eq!(
        ids_of(store.snapshots(None).unwrap()),
        [newest, second, first]
    );
    let of_data = store.snapshots(Some(Path::new("/data"))).unwrap();
    assert_eq!(ids_of(of_data), [second, first]);
    let of_series = store.snapshots_of_series(&data).unwrap();
    assert_eq!(ids_of(of_series), [second, first]);
}

#[test]
fn saving_thins_out_every_series_but_not_what_is_pinned() {
    let directory = Directory::new();
    let mut store = directory.open();
    let (data, other) = (series("/data"), series("/other"));
    let pinned = save(&mut store, &other, NOW, &tree_of(&["kept"]));
    assert!(store.set_pinned(pinned, true).unwrap());
    assert!(!store.set_pinned(SnapshotId(99), true).unwrap());
    let old = save(&mut store, &other, NOW + 1, &tree_of(&["old"]));
    let last = [2, 3].map(|at| save(&mut store, &other, NOW + at, &tree_of(&[])).0);

    let new = save(&mut store, &data, NOW + 500 * DAY, &small_tree());
    // The two newest of a series stay, however old they are.
    assert_eq!(ids(&store), [new.0, last[1], last[0], pinned.0]);
    assert!(store.snapshot(old).unwrap().is_none());
    // Its paths went with it.
    let gone = "SELECT count(*) FROM path WHERE name = CAST('old' AS BLOB)";
    assert_eq!(number(&store.connection, gone), 0);

    assert!(store.set_pinned(pinned, false).unwrap());
    let newer = save(&mut store, &data, NOW + 501 * DAY, &small_tree());
    assert_eq!(ids(&store), [newer.0, new.0, last[1], last[0]]);
}

#[test]
fn a_clock_that_was_set_back_removes_nothing() {
    let directory = Directory::new();
    let mut store = directory.open();
    let data = series("/data");
    let later = save(&mut store, &data, NOW + 500 * DAY, &small_tree());
    let now = save(&mut store, &data, NOW, &small_tree());
    assert_eq!(ids(&store), [later.0, now.0]);
}

#[test]
fn over_the_limit_the_oldest_go_but_two_of_each_series_stay() {
    let directory = Directory::new();
    let mut store = directory.open();
    let tree = small_tree();
    let mut save_within = |limit, root: &str, at| {
        let key = series(root);
        store
            .save_within(limit, &key, &totals(&key, at), borrowed(&tree))
            .unwrap()
            .0
    };
    let first = save_within(100, "/other", NOW);
    let second = save_within(100, "/data", NOW + 1);
    let third = save_within(100, "/data", NOW + 2);
    let fourth = save_within(100, "/data", NOW + 3);
    // Fifteen rows are there, and nine fit.
    let fifth = save_within(9, "/data", NOW + 4);
    let expected = [fifth, fourth, first];
    assert_eq!(ids(&store), expected, "{second} and {third} go");

    let key = series("/data");
    // Set back: the saved one is the oldest of its series and stays.
    let saved = store
        .save_within(0, &key, &totals(&key, NOW - 1), borrowed(&tree))
        .unwrap()
        .0;
    assert_eq!(ids(&store), [fifth, fourth, first, saved]);
}

#[test]
fn only_paths_that_nothing_needs_go() {
    let directory = Directory::new();
    let mut store = directory.open();
    let data = series("/data");
    let mut deep = small_tree();
    let inner = add(&mut deep, Some(1), b"target", 9 * MIB, DIRECTORY);
    add(&mut deep, Some(inner), b"debug", 8 * MIB, DIRECTORY);
    let first = save(&mut store, &data, NOW, &deep);
    let second = save(&mut store, &data, NOW, &small_tree());

    store.remove_snapshot(first).unwrap();
    assert_eq!(count(&store, "path"), 3);
    assert_eq!(names(&store, second), ["/data", "web-app", "bundle"]);

    store.remove_snapshot(second).unwrap();
    for table in ["path", "series", "snapshot_directory", "snapshot_file"] {
        assert_eq!(count(&store, table), 0, "{table}");
    }
    assert_eq!(number(&store.connection, "PRAGMA freelist_count"), 0);
}

#[test]
fn a_directory_comes_before_its_contents_also_after_others_were_removed() {
    let directory = Directory::new();
    let mut store = directory.open();
    let data = series("/data");
    save(&mut store, &data, NOW, &tree_of(&["a", "b"]));
    let gone = save(&mut store, &data, NOW, &tree_of(&["c", "d", "e"]));
    // Frees the highest ids.
    store.remove_snapshot(gone).unwrap();

    let mut tree = tree_of(&["a", "f"]);
    let new = add(&mut tree, Some(2), b"g", 2 * MIB, DIRECTORY);
    add(&mut tree, Some(new), b"h", 20 * MIB, file(1));
    // Below the directory with the lowest id, after all others got theirs.
    add(&mut tree, Some(1), b"i", 2 * MIB, DIRECTORY);
    let id = save(&mut store, &data, NOW, &tree);
    // `names` checks the order.
    assert_eq!(names(&store, id), ["/data", "a", "f", "g", "h", "i"]);
}

#[test]
fn a_failed_clean_up_does_not_undo_a_save_or_a_removal() {
    let directory = Directory::new();
    let mut store = directory.open();
    let data = series("/data");
    let old = save(&mut store, &data, NOW, &tree_of(&["old"]));
    raw(&directory.database())
        .execute_batch(
            "CREATE TRIGGER stop BEFORE DELETE ON path BEGIN SELECT RAISE(ABORT, 'no'); END",
        )
        .unwrap();

    let new = save(&mut store, &data, NOW + 500 * DAY, &small_tree());
    // Thinning out is undone as a whole.
    assert_eq!(ids(&store), [new.0, old.0]);
    assert!(store.remove_snapshot(old).unwrap());
    assert_eq!(ids(&store), [new.0]);
}

#[test]
fn many_paths_are_removed_quickly() {
    let directory = Directory::new();
    let mut store = directory.open();
    let mut tree = tree_of(&[]);
    for number in 1..100_000 {
        let name = format!("{number}");
        add(&mut tree, Some(number / 8), name.as_bytes(), MIB, DIRECTORY);
    }
    let id = save(&mut store, &series("/data"), NOW, &tree);

    let started = Instant::now();
    assert!(store.remove_snapshot(id).unwrap());
    // Looking through all paths for each one would take many minutes.
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(count(&store, "path"), 0);
}

#[test]
fn two_that_save_at_the_same_time_both_succeed() {
    let directory = Directory::new();
    let mut stores = [directory.open(), directory.open()];
    thread::scope(|scope| {
        for (store, root) in stores.iter_mut().zip(["/data", "/other"]) {
            scope.spawn(move || {
                for round in 0..20 {
                    // The older ones are thinned out while the other one writes.
                    let at = NOW + round * 40 * DAY;
                    save(store, &series(root), at, &tree_of(&["a", "b", "c"]));
                }
            });
        }
    });
    let store = directory.open();
    for root in ["/data", "/other"] {
        let newest = store.snapshots(Some(Path::new(root))).unwrap();
        assert_eq!(newest[0].taken_at, NOW + 19 * 40 * DAY, "{root}");
        assert_eq!(names(&store, newest[0].id).len(), 4);
    }
}

/// Tells the helper which database to save to.
const KILLED_DATABASE: &str = "RECLAIMFS_TEST_KILLED_DATABASE";

/// Entries in each snapshot of the helper.
const KILLED_ENTRIES: usize = 1500;

/// The snapshot with this number. A part of its names is in no other one.
fn large_tree(number: i64) -> Tree {
    let mut tree = tree_of(&[]);
    for entry in 1..KILLED_ENTRIES {
        let name = if entry % 4 == 0 {
            format!("{entry}-of-{number}")
        } else {
            format!("{entry}")
        };
        add(&mut tree, Some(entry / 8), name.as_bytes(), MIB, DIRECTORY);
    }
    tree
}

/// Not a test of its own: the program that the next test kills.
#[test]
#[ignore = "started by the test that kills it"]
fn saves_until_killed() {
    let Some(database) = env::var_os(KILLED_DATABASE) else {
        return;
    };
    let mut store = Store::open(Path::new(&database)).unwrap();
    let last = store.snapshots(None).unwrap()[0].taken_at;
    let mut out = io::stdout().lock();
    // Ends by itself if the test that started it is gone.
    for round in 1..1000 {
        // So far apart that older ones are thinned out with each save.
        let at = last + round * 40 * DAY;
        let tree = large_tree(at);
        if writeln!(out, "saving").is_err() {
            return;
        }
        save(&mut store, &series("/data"), at, &tree);
        if writeln!(out, "saved").is_err() {
            return;
        }
    }
}

fn start_saving(database: &Path) -> (Child, BufReader<ChildStdout>) {
    let mut child = Command::new(env::current_exe().unwrap())
        .args([
            "store::tests::snapshots::saves_until_killed",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env(KILLED_DATABASE, database)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    (child, output)
}

/// Waits for a line of the helper that ends like this. The test harness writes on the same lines.
fn wait_for(output: &mut impl BufRead, end: &str) {
    let mut line = String::new();
    while !line.trim_end().ends_with(end) {
        line.clear();
        assert_ne!(output.read_line(&mut line).unwrap(), 0, "the helper ended");
    }
}

#[test]
fn killed_while_writing_all_earlier_snapshots_stay() {
    let directory = Directory::new();
    let mut store = directory.open();
    let data = series("/data");
    let pinned: Vec<_> = (0..2)
        .map(|number| {
            let id = save(&mut store, &data, NOW + number, &large_tree(number));
            store.set_pinned(id, true).unwrap();
            (id, store.records(id).unwrap())
        })
        .collect();
    drop(store);

    // How long one save takes here.
    let (mut child, mut output) = start_saving(&directory.database());
    wait_for(&mut output, "saved");
    wait_for(&mut output, "saving");
    let started = Instant::now();
    wait_for(&mut output, "saved");
    let one_save = started.elapsed();
    child.kill().unwrap();
    child.wait().unwrap();

    let mut random = 1_u64;
    let mut interrupted = 0;
    for kill in 0..100 {
        let (mut child, mut output) = start_saving(&directory.database());
        wait_for(&mut output, "saving");
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let thousandths = u32::try_from((random >> 33) % 1500).unwrap();
        thread::sleep(one_save * thousandths / 1000);
        child.kill().unwrap();
        child.wait().unwrap();
        let mut rest = String::new();
        output.read_to_string(&mut rest).unwrap();
        interrupted += u32::from(!rest.contains("saved"));

        let mut store = directory.open();
        let connection = &store.connection;
        let broken = format!(
            "SELECT count(*) FROM snapshot WHERE entry_count != {KILLED_ENTRIES} OR entry_count !=
                 (SELECT count(*) FROM snapshot_directory WHERE snapshot_id = snapshot.id)
                 + (SELECT count(*) FROM snapshot_file WHERE snapshot_id = snapshot.id)"
        );
        assert_eq!(number(connection, &broken), 0, "kill {kill}");
        let sound: String = connection
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(sound, "ok", "kill {kill}");
        for (id, records) in &pinned {
            assert_eq!(&store.records(*id).unwrap(), records, "kill {kill}");
        }
        assert!(store.set_pinned(pinned[0].0, true).unwrap(), "kill {kill}");
    }
    // Otherwise the times missed what they are meant to hit.
    assert!((20..100).contains(&interrupted), "{interrupted}");

    let mut store = directory.open();
    let id = save(&mut store, &data, NOW + 10_000 * DAY, &large_tree(1));
    assert_eq!(store.records(id).unwrap().len(), KILLED_ENTRIES);
    for snapshot in store.snapshots(None).unwrap() {
        assert_eq!(names(&store, snapshot.id).len(), KILLED_ENTRIES);
    }
}

/// 20,000 directories and 3,000 large files, of which a few percent change from day to day.
fn day_of_a_disk(day: i64) -> Tree {
    const DIRECTORIES: usize = 20_000;
    const FILES: usize = 3_000;
    // Which entries are new: one in `every` is replaced every `every` days, at its own time.
    let generation = |entry: usize, every: i64| (day + i64::try_from(entry).unwrap()) / every;
    // One in 33 has another size each day.
    let size = |entry: usize, base: u64| {
        let moved = generation(entry, 33).unsigned_abs();
        base + moved * MIB
    };
    let mut tree = Tree::new();
    add(&mut tree, None, b"/data", 1 << 40, DIRECTORY);
    for entry in 1..DIRECTORIES {
        // Only directories without directories in them come and go.
        let name = if entry > DIRECTORIES / 8 {
            format!("directory-{entry}-{}", generation(entry, 200))
        } else {
            format!("directory-{entry}")
        };
        let bytes = size(entry, 2 * MIB);
        add(
            &mut tree,
            Some(entry / 8),
            name.as_bytes(),
            bytes,
            DIRECTORY,
        );
    }
    for entry in 0..FILES {
        let name = format!("file-{entry}-{}", generation(entry, 100));
        let parent = (entry * 7) % DIRECTORIES;
        let bytes = size(entry, 20 * MIB);
        add(
            &mut tree,
            Some(parent),
            name.as_bytes(),
            bytes,
            file(entry as u64),
        );
    }
    tree
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort_unstable();
    times[times.len() / 2]
}

#[test]
#[ignore = "a measurement, run it with --release and --nocapture"]
fn measure_snapshots() {
    let directory = Directory::new();
    let mut store = directory.open();
    let data = series("/data");
    let (mut saves, mut reads) = (Vec::new(), Vec::new());
    for day in 0..420 {
        let tree = day_of_a_disk(day);
        let started = Instant::now();
        let id = save(&mut store, &data, NOW + day * DAY, &tree);
        let save_time = started.elapsed();
        let started = Instant::now();
        assert_eq!(store.records(id).unwrap().len(), tree.len());
        // Once as many go as come.
        if day >= 370 {
            saves.push(save_time);
            reads.push(started.elapsed());
        }
    }
    let left = ids(&store).len();
    drop(store);
    let bytes = fs::metadata(directory.database()).unwrap().len();
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "save {:?}, read {:?}, {left} snapshots, {bytes} bytes",
        median(saves),
        median(reads),
    )
    .unwrap();
}
