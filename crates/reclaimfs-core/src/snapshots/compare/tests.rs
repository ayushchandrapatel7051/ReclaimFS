//! Comparisons of made-up trees, of which everything is known. The snapshots are built from them by
//! hand, and what the comparison says is held against sums over the whole trees.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::*;
use crate::snapshots::{DIRECTORY_BYTES, Details, FILE_BYTES, Record, SeriesKey};

const ROOT: &str = "/data";
const K: u64 = 1024;
const M: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    /// The space that the directory itself takes.
    Directory(u64),
    File {
        bytes: u64,
        inode: u64,
    },
}

/// Everything on a made-up disk, by the path below the scanned directory.
#[derive(Debug, Clone, Default)]
struct World {
    entries: BTreeMap<PathBuf, Entry>,
    /// Directories that could not be read completely.
    unreadable: BTreeSet<PathBuf>,
}

impl World {
    /// Files with their sizes. The directories around them are made as needed, and take no space of
    /// their own. Every path gets the same inode in every world.
    fn new(files: &[(&str, u64)]) -> Self {
        let mut world = Self::default();
        for &(path, bytes) in files {
            let inode = path.bytes().fold(1, |hash: u64, byte| {
                hash.wrapping_mul(31).wrapping_add(byte.into())
            });
            world.add(path, bytes, inode);
        }
        world
    }

    fn add(&mut self, path: &str, bytes: u64, inode: u64) {
        let path = PathBuf::from(path);
        for around in path.ancestors().skip(1) {
            self.entries
                .entry(around.into())
                .or_insert(Entry::Directory(0));
        }
        self.entries.insert(path, Entry::File { bytes, inode });
    }

    /// The same world with a file under another path.
    fn moved(mut self, from: &str, to: &str) -> Self {
        let Some(Entry::File { bytes, inode }) = self.entries.remove(Path::new(from)) else {
            panic!("there is no file {from}");
        };
        self.add(to, bytes, inode);
        self
    }

    fn size(&self, directory: &Path) -> u64 {
        self.entries
            .iter()
            .filter(|(path, _)| path.starts_with(directory))
            .map(|(_, &entry)| match entry {
                Entry::Directory(own) => own,
                Entry::File { bytes, .. } => bytes,
            })
            .sum()
    }

    /// What a snapshot holds. `ids` gives each path the same number in every snapshot.
    fn records(&self, ids: &HashMap<PathBuf, i64>) -> Vec<Stored> {
        let root = (PathBuf::new(), Entry::Directory(0));
        let entries = std::iter::once(root).chain(
            self.entries
                .iter()
                .filter(|(path, _)| !path.as_os_str().is_empty())
                .map(|(path, &entry)| (path.clone(), entry)),
        );
        let mut records = Vec::new();
        for (path, entry) in entries {
            let is_root = path.as_os_str().is_empty();
            let (allocated_bytes, details) = match entry {
                Entry::Directory(_) => {
                    let size = self.size(&path);
                    if size < DIRECTORY_BYTES && !is_root {
                        continue;
                    }
                    let complete = !self.unreadable.iter().any(|at| at.starts_with(&path));
                    let details = Details::Directory {
                        file_count: 0,
                        complete,
                    };
                    (size, details)
                }
                Entry::File { bytes, inode } => {
                    if bytes < FILE_BYTES {
                        continue;
                    }
                    (bytes, Details::File { modified: 7, inode })
                }
            };
            let record = Record {
                parent: path.parent().map(|parent| ids[parent]),
                name: path
                    .file_name()
                    .map_or_else(|| OsString::from(ROOT), OsString::from),
                allocated_bytes,
                details,
            };
            records.push((ids[&path], record));
        }
        records
    }
}

fn snapshot(world: &World, id: i64, taken_at: i64) -> Snapshot {
    Snapshot {
        id: SnapshotId(id),
        root: ROOT.into(),
        taken_at,
        allocated_bytes: world.size(Path::new("")),
        file_count: 0,
        directory_count: 0,
        unreadable_count: 0,
        volume: None,
        pinned: false,
    }
}

fn between(before: &World, after: &World, seconds: i64) -> Comparison {
    let paths: BTreeSet<&Path> = before
        .entries
        .keys()
        .chain(after.entries.keys())
        .map(PathBuf::as_path)
        .chain([Path::new("")])
        .collect();
    // A directory comes before what is in it in this order, as in the database.
    let ids: HashMap<PathBuf, i64> = paths.into_iter().map(PathBuf::from).zip(1..).collect();
    describe(
        snapshot(before, 1, 0),
        snapshot(after, 2, seconds),
        before.records(&ids),
        after.records(&ids),
    )
}

fn compared(before: &World, after: &World) -> Comparison {
    between(before, after, 86_400)
}

/// Rows as (path below the scanned directory, bytes, whether it is the rest).
fn rows(growths: &[Growth]) -> Vec<(String, u64, bool)> {
    growths
        .iter()
        .map(|growth| (short(&growth.path), growth.bytes, growth.is_rest))
        .collect()
}

fn short(path: &Path) -> String {
    path.strip_prefix(ROOT).unwrap().display().to_string()
}

fn row(path: &str, bytes: u64) -> (String, u64, bool) {
    (path.into(), bytes, false)
}

fn rest(path: &str, bytes: u64) -> (String, u64, bool) {
    (path.into(), bytes, true)
}

/// Many files of 100 KiB in one directory.
fn small_files(world: &mut World, directory: &str, count: u64) {
    for number in 0..count {
        let path = format!("{directory}/{number}");
        world.add(&path, 100 * K, 1000 + number);
    }
}

/// A name, the files that are new, and the rows that they give.
type Case = (
    &'static str,
    &'static [(&'static str, u64)],
    Vec<(String, u64, bool)>,
);

#[test]
fn growth_is_named_where_it_happened_and_only_once() {
    let cases: [Case; 5] = [
        (
            "deep inside",
            &[("a/b/c/d/model.bin", 900 * M)],
            vec![row("a/b/c/d/model.bin", 900 * M)],
        ),
        (
            "in two folders",
            &[("web-app/x.bin", 200 * M), ("ml-lab/y.bin", 200 * M)],
            vec![row("ml-lab/y.bin", 200 * M), row("web-app/x.bin", 200 * M)],
        ),
        (
            "mostly in one file of a folder",
            &[
                ("cache/model.bin", 700 * M),
                ("cache/1/part", 10 * M),
                ("cache/2/part", 10 * M),
                ("cache/3/part", 10 * M),
                ("cache/4/part", 10 * M),
                ("cache/5/part", 10 * M),
                ("cache/6/part", 10 * M),
            ],
            vec![row("cache/model.bin", 700 * M), rest("cache", 60 * M)],
        ),
        (
            "a little rest",
            &[("cache/model.bin", 700 * M), ("cache/note", 2 * M)],
            vec![row("cache/model.bin", 700 * M)],
        ),
        (
            "in a file next to a folder",
            &[("big.iso", 300 * M), ("web-app/x.bin", 100 * M)],
            vec![row("big.iso", 300 * M), row("web-app/x.bin", 100 * M)],
        ),
    ];
    for (name, files, expected) in cases {
        let comparison = compared(&World::default(), &World::new(files));
        assert_eq!(rows(&comparison.grown), expected, "{name}");
        assert_eq!(comparison.shrunk, [], "{name}");
    }
}

#[test]
fn many_small_changes_all_over_a_folder_are_one_row() {
    let mut after = World::new(&[]);
    for number in 0..100 {
        small_files(&mut after, &format!("build/{number}"), 20);
    }
    let comparison = compared(&World::default(), &after);
    assert_eq!(rows(&comparison.grown), [row("build", 2000 * 100 * K)]);
}

#[test]
fn no_more_than_ten_rows_and_the_largest_first() {
    let mut after = World::default();
    for number in 0..15_u64 {
        let path = format!("{number:02}/data.bin");
        after.add(&path, (100 + number % 2) * M, number + 1);
    }
    let comparison = compared(&World::default(), &after);
    let paths: Vec<String> = rows(&comparison.grown)
        .into_iter()
        .map(|row| row.0)
        .collect();
    let expected = [1, 3, 5, 7, 9, 11, 13, 0, 2, 4].map(|number| format!("{number:02}/data.bin"));
    assert_eq!(paths, expected);
}

#[test]
fn a_loss_does_not_hide_a_growth_in_the_same_folder() {
    let before = World::new(&[("lab/old.bin", 500 * M)]);
    let after = World::new(&[("lab/new.bin", 500 * M + K)]);
    let comparison = compared(&before, &after);
    assert_eq!(rows(&comparison.grown), [row("lab/new.bin", 500 * M + K)]);
    assert_eq!(rows(&comparison.shrunk), [row("lab/old.bin", 500 * M)]);
}

#[test]
fn a_folder_that_crosses_the_limit_grows_only_by_what_it_grew() {
    let small = 950 * K;
    let large = 1050 * K;
    let lab = |bytes| World::new(&[("lab/notes", bytes), ("other/film", 50 * M)]);
    let grown = compared(&lab(small), &lab(large));
    assert_eq!((grown.grown_bytes, grown.shrunk_bytes), (large - small, 0));
    let shrunk = compared(&lab(large), &lab(small));
    assert_eq!(
        (shrunk.grown_bytes, shrunk.shrunk_bytes),
        (0, large - small)
    );
}

#[test]
fn a_file_that_crosses_the_limit_grows_only_by_what_it_grew() {
    let lab = |bytes| World::new(&[("lab/disk.img", bytes), ("lab/other", 50 * M)]);
    let grown = compared(&lab(15 * M), &lab(17 * M));
    assert_eq!((grown.grown_bytes, grown.shrunk_bytes), (2 * M, 0));
    let shrunk = compared(&lab(17 * M), &lab(15 * M));
    assert_eq!((shrunk.grown_bytes, shrunk.shrunk_bytes), (0, 2 * M));
}

#[test]
fn a_new_large_file_is_new_in_full_if_nothing_else_changed() {
    let before = World::new(&[("lab/other", 10 * M), ("lab/more", 10 * M)]);
    let mut after = before.clone();
    after.add("lab/film", 20 * M, 9);
    let comparison = compared(&before, &after);
    assert_eq!(rows(&comparison.grown), [row("lab/film", 20 * M)]);
}

#[test]
fn a_moved_file_is_neither_growth_nor_loss() {
    let cases = [
        ("downloads/a.iso", "videos/a.iso"),
        ("lab/a.bin", "lab/b.bin"),
        ("lab/x/a.bin", "lab/y/z/a.bin"),
        ("lab/a.bin", "lab/y/a.bin"),
        ("a.bin", "b.bin"),
    ];
    for (from, to) in cases {
        let before = World::new(&[(from, 500 * M)]);
        let comparison = compared(&before, &before.clone().moved(from, to));
        assert_eq!(comparison.grown, [], "{from} to {to}");
        assert_eq!(comparison.shrunk, [], "{from} to {to}");
        assert_eq!((comparison.grown_bytes, comparison.shrunk_bytes), (0, 0));
        assert_eq!(
            (comparison.moved_count, comparison.moved_files.len()),
            (1, 1)
        );
        assert_eq!(short(&comparison.moved_files[0].from), from);
        assert_eq!(short(&comparison.moved_files[0].to), to);
        assert_eq!(comparison.new_files.count, 0);
        assert_eq!(comparison.deleted_files.count, 0);
    }
}

#[test]
fn an_inode_that_was_given_to_another_file_is_not_a_move() {
    let before = {
        let mut world = World::default();
        world.add("lab/a.bin", 500 * M, 5);
        world
    };
    let mut after = World::default();
    after.add("lab/b.bin", 400 * M, 5);
    let comparison = compared(&before, &after);
    assert_eq!(comparison.moved_count, 0);
    assert_eq!(comparison.new_files.count, 1);
    assert_eq!(comparison.deleted_files.count, 1);
}

#[test]
fn a_file_that_is_still_at_its_old_path_was_not_moved_there_from() {
    let mut before = World::default();
    before.add("a/one", 20 * M, 5);
    let mut after = before.clone();
    after.add("b/two", 20 * M, 5);
    let comparison = compared(&before, &after);
    assert_eq!(comparison.moved_count, 0);
    assert_eq!(comparison.new_files.count, 1);
}

#[test]
fn a_rotated_log_and_the_new_one_are_told_apart() {
    let mut before = World::default();
    before.add("app.log", 40 * M, 1);
    let mut after = before.clone().moved("app.log", "app.log.1");
    after.add("app.log", 30 * M, 2);
    let comparison = compared(&before, &after);
    assert_eq!(comparison.moved_count, 1);
    assert_eq!(comparison.new_files.count, 1);
    assert_eq!(comparison.deleted_files.count, 0);
    assert_eq!(rows(&comparison.grown), [row("app.log", 30 * M)]);
    assert_eq!(comparison.growing_logs.len(), 1);
    assert_eq!(comparison.growing_logs[0].bytes_per_day, 30 * M);
}

#[test]
fn of_several_candidates_the_same_name_is_taken() {
    let mut before = World::default();
    before.add("a/first", 20 * M, 5);
    before.add("a/second", 20 * M, 5);
    let mut after = World::default();
    after.add("b/second", 20 * M, 5);
    let comparison = compared(&before, &after);
    assert_eq!(short(&comparison.moved_files[0].from), "a/second");
}

#[test]
fn all_moved_files_are_counted_and_the_hundred_largest_listed() {
    let mut before = World::default();
    let mut after = World::default();
    for number in 0..120_u64 {
        before.add(&format!("a/{number:03}"), (20 + number) * M, number + 1);
        after.add(&format!("b/{number:03}"), (20 + number) * M, number + 1);
    }
    let comparison = compared(&before, &after);
    assert_eq!(comparison.moved_count, 120);
    assert_eq!(comparison.moved_files.len(), 100);
    assert_eq!(short(&comparison.moved_files[0].to), "b/119");
    assert_eq!(short(&comparison.moved_files[99].to), "b/020");
}

#[test]
fn a_list_of_files_holds_a_hundred_and_counts_all() {
    let mut after = World::default();
    for number in 0..150_u64 {
        after.add(&format!("{number:03}"), 20 * M, number + 1);
    }
    let comparison = compared(&World::default(), &after);
    let new = &comparison.new_files;
    assert_eq!((new.count, new.allocated_bytes), (150, 150 * 20 * M));
    assert_eq!(new.files.len(), 100);
    assert_eq!(short(&new.files[99].path), "099");
}

#[test]
fn a_row_is_not_exact_if_something_could_not_be_read_on_either_side() {
    let before = World::new(&[("a/old", 30 * M), ("b/old", 30 * M)]);
    let mut after = before.clone();
    after.add("a/new", 100 * M, 1);
    after.add("b/new", 100 * M, 2);
    let mut unreadable = before.clone();
    unreadable.unreadable.insert("a".into());
    let comparison = compared(&unreadable, &after);
    let exact: Vec<(String, bool)> = comparison
        .grown
        .iter()
        .map(|growth| (short(&growth.path), growth.exact))
        .collect();
    assert_eq!(exact, [("a/new".into(), false), ("b/new".into(), true)]);
}

#[test]
fn fast_logs_come_first_and_the_rate_is_per_day() {
    let before = World::new(&[
        ("srv/logs/access", 20 * M),
        ("srv/error.LOG", 20 * M),
        ("srv/slow.log", 20 * M),
        ("srv/data.bin", 20 * M),
    ]);
    let mut after = World::new(&[
        ("srv/logs/access", 40 * M),
        ("srv/error.LOG", 80 * M),
        ("srv/slow.log", 21 * M),
        ("srv/data.bin", 90 * M),
    ]);
    after.add("srv/appeared.log", 21 * M, 1);
    after.add("srv/old.log.gz", 90 * M, 2);
    let comparison = between(&before, &after, 2 * 86_400);
    let logs: Vec<_> = comparison
        .growing_logs
        .iter()
        .map(|log| (short(&log.path), log.before_bytes, log.bytes_per_day))
        .collect();
    let expected = [
        ("srv/error.LOG".to_owned(), Some(20 * M), 30 * M),
        ("srv/logs/access".to_owned(), Some(20 * M), 10 * M),
        // At least 5 MiB in two days, as it may have had almost 16 MiB before.
        ("srv/appeared.log".to_owned(), None, 5 * M / 2),
    ];
    assert_eq!(logs, expected);
}

#[test]
fn a_time_between_scans_of_less_than_an_hour_counts_as_an_hour() {
    let before = World::new(&[("app.log", 20 * M)]);
    let after = World::new(&[("app.log", 22 * M)]);
    let cases = [
        (0, 2 * M * 24),
        (5, 2 * M * 24),
        (3599, 2 * M * 24),
        (3600, 2 * M * 24),
        (7200, 2 * M * 12),
    ];
    for (seconds, per_day) in cases {
        let comparison = between(&before, &after, seconds);
        assert_eq!(
            comparison.growing_logs[0].bytes_per_day, per_day,
            "{seconds} seconds"
        );
    }
}

#[test]
fn twenty_logs_are_listed() {
    let mut after = World::default();
    for number in 0..25_u64 {
        after.add(&format!("log/{number:02}"), (40 + number) * M, number + 1);
    }
    let comparison = compared(&World::default(), &after);
    assert_eq!(comparison.growing_logs.len(), 20);
    assert_eq!(short(&comparison.growing_logs[0].path), "log/24");
}

/// Numbers that look random and are the same in every run.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }

    /// Mostly close to the two limits, where the mistakes would be.
    fn size(&mut self) -> u64 {
        match self.below(5) {
            0 => self.below(300 * K),
            1 => 400 * K + self.below(900 * K),
            2 => 2 * M + self.below(10 * M),
            3 => 15 * M + self.below(2 * M),
            _ => 17 * M + self.below(200 * M),
        }
    }
}

struct Maker {
    random: Random,
    next: u64,
}

impl Maker {
    fn directory(&mut self, world: &mut World, path: &Path, depth: u32) {
        let own = self.random.below(2) * 4 * K;
        world.entries.insert(path.into(), Entry::Directory(own));
        for _ in 0..self.random.below(4) {
            self.file(world, path);
        }
        if depth < 3 {
            for _ in 0..self.random.below(4) {
                self.next += 1;
                let inside = path.join(format!("d{}", self.next));
                self.directory(world, &inside, depth + 1);
            }
        }
    }

    fn file(&mut self, world: &mut World, directory: &Path) {
        self.next += 1;
        let entry = Entry::File {
            bytes: self.random.size(),
            inode: self.next,
        };
        world
            .entries
            .insert(directory.join(format!("f{}", self.next)), entry);
    }

    /// A later state of the same disk.
    fn later(&mut self, before: &World) -> World {
        let mut after = before.clone();
        let paths: Vec<PathBuf> = before.entries.keys().skip(1).cloned().collect();
        for path in paths {
            let Some(&entry) = after.entries.get(&path) else {
                continue;
            };
            match (entry, self.random.below(12)) {
                (Entry::File { inode, .. }, 0 | 1) => {
                    let bytes = self.random.size();
                    after.entries.insert(path, Entry::File { bytes, inode });
                }
                (_, 2) => {
                    after.entries.retain(|at, _| !at.starts_with(&path));
                }
                (Entry::File { .. }, 3 | 4) => {
                    let directories: Vec<PathBuf> = after
                        .entries
                        .iter()
                        .filter(|(_, entry)| matches!(entry, Entry::Directory(_)))
                        .map(|(path, _)| path.clone())
                        .collect();
                    let chosen = self.random.below(directories.len() as u64);
                    let chosen = &directories[usize::try_from(chosen).unwrap()];
                    self.next += 1;
                    let to = chosen.join(format!("m{}", self.next));
                    after.entries.remove(&path);
                    after.entries.insert(to, entry);
                    // Sometimes another file takes the old name.
                    if self.random.below(3) == 0 {
                        self.next += 1;
                        let entry = Entry::File {
                            bytes: self.random.size(),
                            inode: self.next,
                        };
                        after.entries.insert(path, entry);
                    }
                }
                (Entry::Directory(_), 5) => self.file(&mut after, &path),
                (Entry::Directory(_), 6) => {
                    self.next += 1;
                    let inside = path.join(format!("d{}", self.next));
                    self.directory(&mut after, &inside, 2);
                }
                (Entry::Directory(_), 7) => {
                    after.entries.retain(|at, _| !at.starts_with(&path));
                    self.next += 1;
                    let entry = Entry::File {
                        bytes: self.random.size(),
                        inode: self.next,
                    };
                    after.entries.insert(path, entry);
                }
                _ => {}
            }
        }
        after
    }
}

/// What grew and shrunk, path by path, over the whole trees: slow and obvious.
struct Truth(Vec<(PathBuf, i64)>);

impl Truth {
    fn new(before: &World, after: &World) -> Self {
        let large = |world: &World| -> Vec<(PathBuf, u64, u64)> {
            world
                .entries
                .iter()
                .filter_map(|(path, &entry)| match entry {
                    Entry::File { bytes, inode } if bytes >= FILE_BYTES => {
                        Some((path.clone(), bytes, inode))
                    }
                    _ => None,
                })
                .collect()
        };
        let has = |world: &World, path: &Path, inode: u64| matches!(world.entries.get(path), Some(&Entry::File { inode: found, .. }) if found == inode);
        // A moved file is no change, and what takes its old path, or had its new one, is not weighed
        // against it.
        let (mut left, mut arrived) = (BTreeSet::new(), BTreeSet::new());
        for (from, bytes, inode) in large(before) {
            for (to, now, other) in large(after) {
                if (inode, bytes) != (other, now)
                    || has(after, &from, inode)
                    || has(before, &to, inode)
                {
                    continue;
                }
                left.insert(from.clone());
                arrived.insert(to);
            }
        }
        // By path, whether it is a directory, and whether it is a file that was moved.
        let sizes = |world: &World, moved: &BTreeSet<PathBuf>| {
            world
                .entries
                .iter()
                .map(|(path, &entry)| {
                    let is_moved = moved.contains(path);
                    let (is_directory, bytes) = match entry {
                        Entry::Directory(own) => (true, own),
                        Entry::File { .. } if is_moved => (false, 0),
                        Entry::File { bytes, .. } => (false, bytes),
                    };
                    ((path.clone(), is_directory, is_moved), bytes)
                })
                .collect::<BTreeMap<_, _>>()
        };
        let (old, new) = (sizes(before, &left), sizes(after, &arrived));
        let keys: BTreeSet<_> = old.keys().chain(new.keys()).collect();
        let change = |key| {
            let size = |side: &BTreeMap<_, u64>| side.get(key).map_or(0, |&it| it.cast_signed());
            size(&new) - size(&old)
        };
        Self(
            keys.into_iter()
                .map(|key| (key.0.clone(), change(key)))
                .collect(),
        )
    }

    fn grown(&self, directory: &Path) -> u64 {
        self.below(directory)
            .map(|change| change.max(0).unsigned_abs())
            .sum()
    }

    fn shrunk(&self, directory: &Path) -> u64 {
        self.below(directory)
            .map(|change| change.min(0).unsigned_abs())
            .sum()
    }

    fn below<'a>(&'a self, directory: &'a Path) -> impl Iterator<Item = i64> + 'a {
        self.0
            .iter()
            .filter(move |(path, _)| path.starts_with(directory))
            .map(|&(_, change)| change)
    }
}

#[test]
fn random_trees_never_show_more_change_than_there_was() {
    let mut moves = 0;
    for seed in 1..=1500_u64 {
        let mut maker = Maker {
            random: Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15)),
            next: 0,
        };
        let mut before = World::default();
        maker.directory(&mut before, Path::new(""), 0);
        let after = maker.later(&before);
        let comparison = compared(&before, &after);
        let truth = Truth::new(&before, &after);
        let all = Path::new("");
        moves += comparison.moved_count;

        let difference = after.size(all).cast_signed() - before.size(all).cast_signed();
        assert_eq!(
            comparison.grown_bytes.cast_signed() - comparison.shrunk_bytes.cast_signed(),
            difference,
            "seed {seed}"
        );
        assert!(comparison.grown_bytes <= truth.grown(all), "seed {seed}");
        assert!(comparison.shrunk_bytes <= truth.shrunk(all), "seed {seed}");
        let sides = [
            (&comparison.grown, comparison.grown_bytes, true),
            (&comparison.shrunk, comparison.shrunk_bytes, false),
        ];
        for (growths, total, grows) in sides {
            assert!(growths.len() <= 10, "seed {seed}");
            let listed: u64 = growths.iter().map(|growth| growth.bytes).sum();
            assert!(listed <= total, "seed {seed}");
            for growth in growths {
                let path = Path::new(&growth.path).strip_prefix(ROOT).unwrap();
                let real = if grows {
                    truth.grown(path)
                } else {
                    truth.shrunk(path)
                };
                // Of an entry that one snapshot has not, the size there is a guess within the limit.
                let off = if growth.before_bytes.is_some() && growth.after_bytes.is_some() {
                    0
                } else if growth.kind == Kind::Directory {
                    DIRECTORY_BYTES
                } else {
                    FILE_BYTES
                };
                assert!(growth.bytes <= real + off, "seed {seed}: {growth:?}");
            }
        }
    }
    // Otherwise the trees do not try what they should.
    assert!(moves > 500);
}

#[test]
fn where_nothing_is_small_the_figures_are_the_real_ones() {
    let before = World::new(&[
        ("a/x", 100 * M),
        ("a/b/y", 200 * M),
        ("c/z", 50 * M),
        ("c/w", 60 * M),
    ]);
    let mut after = before.clone().moved("c/z", "a/z");
    after.add("a/b/y", 120 * M, 1);
    after.add("d/new", 70 * M, 2);
    after.entries.remove(Path::new("c/w"));
    let comparison = compared(&before, &after);
    let truth = Truth::new(&before, &after);
    let all = Path::new("");
    assert_eq!(comparison.grown_bytes, truth.grown(all));
    assert_eq!(comparison.shrunk_bytes, truth.shrunk(all));
}

/// Saves a snapshot of 20,000 directories and 3,000 files. The files lie from `first` on.
fn save_large(store: &mut Store, series: &SeriesKey, taken_at: i64, first: u64) -> SnapshotId {
    let mut entries = vec![(None, ROOT.to_owned(), 3000 * 20 * M + 1, true)];
    for group in 0..20 {
        entries.push((Some(0), format!("group-{group}"), 3000 * M, true));
    }
    for number in 0..20_000 {
        entries.push((Some(1 + number % 20), format!("{number}"), 2 * M, true));
    }
    for number in first..first + 3000 {
        let directory = 21 + number * 7 % 20_000;
        entries.push((Some(directory), format!("{number}"), 20 * M, false));
    }
    let records = entries
        .iter()
        .enumerate()
        .map(|(id, (parent, name, bytes, is_directory))| {
            let details = if *is_directory {
                Details::Directory {
                    file_count: 0,
                    complete: true,
                }
            } else {
                Details::File {
                    modified: 7,
                    inode: name.parse().unwrap(),
                }
            };
            let record = Record {
                parent: *parent,
                name: OsStr::new(name),
                allocated_bytes: *bytes,
                details,
            };
            (id as u64, record)
        });
    let totals = snapshot(&World::default(), 0, taken_at);
    store.save_snapshot(series, &totals, records).unwrap()
}

#[test]
#[ignore = "a measurement, run it with --release"]
#[expect(
    clippy::disallowed_methods,
    reason = "removes the directory that this test created"
)]
fn large_snapshots_compare_quickly() {
    let directory = std::env::temp_dir().join(format!("reclaimfs-compare-{}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let mut store = Store::open(&directory.join("reclaimfs.db")).unwrap();
    let series = SeriesKey {
        volume: "disk".into(),
        root: ROOT.into(),
        left_out: [0; 32],
    };
    let first = save_large(&mut store, &series, 0, 1);
    // A thousand files are gone and as many are new.
    let second = save_large(&mut store, &series, 86_400, 1001);
    let started = Instant::now();
    let comparison = compare(&store, first, second).unwrap();
    let elapsed = started.elapsed();
    std::fs::remove_dir_all(&directory).unwrap();
    assert_eq!(comparison.new_files.count, 1000);
    assert!(elapsed < Duration::from_millis(100), "{elapsed:?}");
    writeln!(std::io::stderr(), "compared in {elapsed:?}").unwrap();
}
