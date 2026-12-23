//! Searches in small directories on the disk.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::ffi::OsStr;
use std::fs::{self, File, FileTimes};
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;
use crate::detect::Reclaimable;
use crate::scan::{ScanOptions, scan};
use crate::store::{Digests, FileState, Store, StoreError};
use crate::tree::NodeRef;

/// A directory of its own for one test, removed when the test ends.
pub(super) struct Sample(PathBuf);

impl Sample {
    /// Creates files with their contents.
    pub(super) fn new(files: &[(&str, &[u8])]) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("reclaimfs-duplicates-{}-{number}", std::process::id());
        let root = std::env::temp_dir().join(name);
        fs::create_dir(&root).unwrap();
        // Scans report canonical paths.
        let sample = Self(fs::canonicalize(root).unwrap());
        for (path, contents) in files {
            sample.add(path, contents);
        }
        sample
    }

    pub(super) fn add(&self, path: &str, contents: &[u8]) {
        let full = self.0.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        let mut file = File::create_new(full).unwrap();
        file.write_all(contents).unwrap();
    }

    pub(super) fn link(&self, file: &str, name: &str) {
        fs::hard_link(self.0.join(file), self.0.join(name)).unwrap();
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }

    pub(super) fn scan(&self) -> Scan {
        let options = ScanOptions::default();
        scan(&self.0, &options, &CancelToken::default(), |_| {}).unwrap()
    }

    /// The path of an entry, inside the sample.
    pub(super) fn inside(&self, path: &Path) -> String {
        let path = path.strip_prefix(&self.0).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Sample {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the directory that this test created"
    )]
    fn drop(&mut self) {
        // Leftovers in the temporary directory are no reason to fail.
        let _ = fs::remove_dir_all(&self.0);
    }
}

const EVERYTHING: Listed = Listed {
    offset: 0,
    groups: usize::MAX,
    files: usize::MAX,
};

fn options() -> SearchOptions {
    SearchOptions {
        min_bytes: 1,
        threads: None,
        now: 0,
    }
}

/// Searches with a limit of one byte, and without a store.
fn search(scan: &Scan, managed: &[NodeId]) -> Duplicates {
    let cancel = CancelToken::default();
    let none = None::<(&mut Store, String)>;
    find_from(
        scan,
        managed,
        &options(),
        none,
        &cancel,
        Duration::ZERO,
        |_| {},
    )
    .unwrap()
}

/// The files of each group, by their path in the sample.
fn groups(sample: &Sample, report: &DuplicateReport) -> Vec<Vec<String>> {
    let name = |file: &DuplicateFile| sample.inside(&file.path);
    let names = |group: &DuplicateGroup| group.files.iter().map(name).collect();
    report.groups.iter().map(names).collect()
}

#[test]
fn files_with_the_same_content_are_a_group() {
    let sample = Sample::new(&[
        ("photos/lake.jpg", &[1; 9000]),
        ("backup/lake.jpg", &[1; 9000]),
        ("backup/hill.jpg", &[2; 9000]),
        ("notes.txt", b"short"),
        ("notes (1).txt", b"short"),
    ]);
    let scan = sample.scan();
    let report = search(&scan, &[]).report(&scan, &[], EVERYTHING);
    assert_eq!(
        groups(&sample, &report),
        [
            ["backup/lake.jpg", "photos/lake.jpg"],
            ["notes (1).txt", "notes.txt"],
        ]
    );
    assert_eq!((report.group_count, report.file_count), (2, 4));
    let freed = |position: usize| report.groups[position].files[0].allocated_bytes;
    assert_eq!(report.reclaimable, Reclaimable::Exact(freed(0) + freed(1)));
}

#[test]
fn files_of_different_lengths_are_never_read() {
    let sample = Sample::new(&[("a", &[1; 9000]), ("b", &[1; 9001]), ("c", &[1; 9002])]);
    let scan = sample.scan();
    let report = search(&scan, &[]).report(&scan, &[], EVERYTHING);
    assert_eq!((report.group_count, report.read_bytes), (0, 0));
}

#[test]
fn names_of_one_file_are_no_copies_of_each_other() {
    let sample = Sample::new(&[("one/a", &[1; 9000]), ("two/copy", &[1; 9000])]);
    sample.link("one/a", "one/b");
    let scan = sample.scan();
    let report = search(&scan, &[]).report(&scan, &[], EVERYTHING);
    assert_eq!(groups(&sample, &report), [["one/a", "two/copy"]]);
    let file = &report.groups[0].files[0];
    assert_eq!(sample.inside(&file.other_names[0]), "one/b");
    assert_eq!((file.other_name_count, file.outside_name_count), (1, 0));
}

#[test]
fn a_folder_of_a_program_is_left_out() {
    let sample = Sample::new(&[
        ("store/a", &[1; 9000]),
        ("a", &[1; 9000]),
        ("b", &[1; 9000]),
    ]);
    let scan = sample.scan();
    let store = scan.tree.find(&sample.path().join("store")).unwrap();
    let report = search(&scan, &[store.id()]).report(&scan, &[], EVERYTHING);
    assert_eq!(groups(&sample, &report), [["a", "b"]]);
    assert_eq!(report.left_out_bytes, store.allocated_bytes());
}

#[test]
fn a_file_in_a_folder_to_keep_stays() {
    let sample = Sample::new(&[("kept/a", &[1; 9000]), ("b", &[1; 9000]), ("c", &[1; 9000])]);
    let scan = sample.scan();
    let keep = [sample.path().join("kept")];
    let report = search(&scan, &[]).report(&scan, &keep, EVERYTHING);
    let group = &report.groups[0];
    let reasons: Vec<_> = group.files.iter().map(|file| &file.protected).collect();
    assert_eq!(reasons.iter().filter(|reason| reason.is_some()).count(), 1);
    // Both others can go, because the kept one stays.
    let each = group.files[0].allocated_bytes;
    assert_eq!(group.reclaimable, Reclaimable::Exact(2 * each));
}

/// Stands in for the store: remembers in memory, and can fail or change files on the way.
#[derive(Default)]
struct Remembered {
    files: HashMap<(String, u64), (FileState, Digests)>,
    fails_to_look_up: bool,
    fails_to_remember: bool,
    calls: RefCell<u32>,
    /// Runs when the search asks what is known: after it looked at the files, before it reads them.
    at_look_up: RefCell<Option<Box<dyn FnOnce()>>>,
}

impl search::Memory for Remembered {
    fn digests(
        &self,
        volume: &str,
        files: &[FileState],
        found: &mut dyn FnMut(usize, Digests),
    ) -> Result<(), StoreError> {
        *self.calls.borrow_mut() += 1;
        if let Some(change) = self.at_look_up.borrow_mut().take() {
            change();
        }
        if self.fails_to_look_up {
            return Err(StoreError::NoHome);
        }
        for (position, file) in files.iter().enumerate() {
            match self.files.get(&(volume.to_owned(), file.inode)) {
                Some((state, digests)) if state == file => found(position, *digests),
                _ => {}
            }
        }
        Ok(())
    }

    fn remember(
        &mut self,
        volume: &str,
        files: &[(FileState, Digests)],
        _now: i64,
    ) -> Result<(), StoreError> {
        *self.calls.borrow_mut() += 1;
        if self.fails_to_remember {
            return Err(StoreError::NoHome);
        }
        for &(state, digests) in files {
            let key = (volume.to_owned(), state.inode);
            self.files.insert(key, (state, digests));
        }
        Ok(())
    }
}

/// An hour after the present, so that a store takes files that were just written.
fn later() -> SearchOptions {
    let present = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    SearchOptions {
        now: i64::try_from(present.as_secs()).unwrap() + 3600,
        ..options()
    }
}

fn threads(count: usize) -> SearchOptions {
    SearchOptions {
        threads: NonZeroUsize::new(count),
        ..later()
    }
}

/// Stands in for the key of the filesystem. The temporary directory can be in memory, and has none then.
const VOLUME: &str = "uuid:test";

fn search_with(
    scan: &Scan,
    options: &SearchOptions,
    store: Option<&mut impl search::Memory>,
    cancel: &CancelToken,
    on_progress: impl FnMut(SearchProgress),
) -> Result<Duplicates, SearchError> {
    let interval = Duration::ZERO;
    let store = store.map(|store| (store, VOLUME.to_owned()));
    find_from(scan, &[], options, store, cancel, interval, on_progress)
}

/// Searches with a store.
fn remembering(scan: &Scan, store: &mut impl search::Memory) -> Duplicates {
    let cancel = CancelToken::default();
    search_with(scan, &later(), Some(store), &cancel, |_| {}).unwrap()
}

fn described(found: &Duplicates, scan: &Scan) -> DuplicateReport {
    found.report(scan, &[], EVERYTHING)
}

/// Bytes of a length that no other `seed` gives.
fn bytes(seed: u8, length: usize) -> Vec<u8> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&[seed]);
    let mut bytes = vec![0; length];
    hasher.finalize_xof().fill(&mut bytes);
    bytes
}

/// Longer than both ends together, so that it has to be read completely.
const LONG: usize = 40_000;
/// What is read of such a file to compare its ends.
const ENDS: u64 = 32 * 1024;

/// `SplitMix64`: small, and the same sequence on every machine.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((value ^ (value >> 31)) % limit as u64).unwrap()
    }
}

const FOLDERS: [&str; 4] = ["", "web-app/", "web-app/build/", "store/"];

/// A file of a random tree. Few lengths and few contents, so that many are equal.
fn random_file(sample: &Sample, random: &mut Random, name: &str, long: bool) {
    let lengths = [0, 1, 100, 5000, LONG];
    let length = lengths[random.below(if long { 5 } else { 4 })];
    let path = sample.path().join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = File::create_new(path).unwrap();
    match random.below(8) {
        // Sparse: a hole, with one byte written somewhere or nowhere.
        0 | 1 if length > 0 => {
            let at = [0, length / 2, length - 1][random.below(3)];
            file.write_all_at(&[u8::try_from(random.below(2)).unwrap()], at as u64)
                .unwrap();
        }
        // The same bytes as a sparse one, but all of them written.
        2 => file.write_all_at(&vec![0; length], 0).unwrap(),
        kind => {
            let mut contents = bytes(u8::try_from(random.below(2)).unwrap(), length);
            // Differs in one byte that the ends do not cover.
            if kind == 3 && length == LONG {
                contents[LONG / 2] ^= 1;
            }
            file.write_all_at(&contents, 0).unwrap();
        }
    }
}

/// All files of the sample, by their path in it.
fn files_of(sample: &Sample) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![sample.path().to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                found.push(sample.inside(&path));
            }
        }
    }
    found.sort();
    found
}

/// Groups of files, each file as all of its names.
type Groups = BTreeSet<BTreeSet<BTreeSet<String>>>;

/// What a search has to find, worked out by comparing all pairs of files byte for byte.
fn reference(sample: &Sample) -> Groups {
    let mut files: HashMap<u64, (BTreeSet<String>, Vec<u8>, bool)> = HashMap::new();
    for name in files_of(sample) {
        let path = sample.path().join(&name);
        let metadata = fs::symlink_metadata(&path).unwrap();
        let file = files.entry(metadata.ino()).or_insert_with(|| {
            let contents = fs::read(&path).unwrap();
            let counts = !contents.is_empty() && metadata.blocks() > 0;
            (BTreeSet::new(), contents, counts)
        });
        file.2 &= !name.starts_with("store/");
        file.0.insert(name);
    }
    let files: Vec<_> = files.into_values().filter(|file| file.2).collect();
    let same = |a: &Vec<u8>| {
        let equal = files.iter().filter(|(_, b, _)| a == b);
        equal.map(|(names, _, _)| names.clone()).collect()
    };
    files
        .iter()
        .map(|(_, contents, _)| same(contents))
        .filter(|group: &BTreeSet<_>| group.len() > 1)
        .collect()
}

fn found_groups(sample: &Sample, scan: &Scan, store: &mut Remembered, count: usize) -> Groups {
    let managed: Vec<_> = scan
        .tree
        .find(&sample.path().join("store"))
        .map(NodeRef::id)
        .into_iter()
        .collect();
    let cancel = CancelToken::default();
    let found = find_from(
        scan,
        &managed,
        &threads(count),
        Some((store, VOLUME.to_owned())),
        &cancel,
        PROGRESS_INTERVAL,
        |_| {},
    )
    .unwrap();
    assert_eq!((found.changed_count, found.unreadable_count), (0, 0));
    described(&found, scan)
        .groups
        .iter()
        .map(|group| {
            let names = |file: &DuplicateFile| {
                std::iter::once(&file.path)
                    .chain(&file.other_names)
                    .map(|path| sample.inside(path))
                    .collect()
            };
            group.files.iter().map(names).collect()
        })
        .collect()
}

#[expect(
    clippy::disallowed_methods,
    reason = "changes files that this test created"
)]
fn change(sample: &Sample, random: &mut Random) {
    let files = files_of(sample);
    for step in 0..=random.below(4) {
        let name = &files[random.below(files.len())];
        let path = sample.path().join(name);
        if !path.exists() {
            continue;
        }
        let open = || File::options().write(true).open(&path).unwrap();
        let length = fs::metadata(&path).unwrap().len();
        match random.below(6) {
            0 if length > 0 => {
                let at = random.below(usize::try_from(length).unwrap()) as u64;
                open().write_all_at(&[7], at).unwrap();
            }
            1 => open().write_all_at(&[7], length).unwrap(),
            2 => open().set_len(length / 2).unwrap(),
            3 => fs::remove_file(&path).unwrap(),
            4 => {
                fs::remove_file(&path).unwrap();
                random_file(sample, random, name, false);
            }
            5 => sample.link(name, &format!("link-{step}")),
            _ => random_file(sample, random, &format!("new-{step}"), false),
        }
    }
}

#[test]
fn random_trees_give_what_comparing_all_pairs_gives() {
    for seed in 0..1000 {
        let mut random = Random(seed);
        let sample = Sample::new(&[]);
        // Long files take time, so only some trees have them.
        let long = seed % 5 == 0;
        for number in 0..2 + random.below(10) {
            let name = format!("{}{number}", FOLDERS[random.below(FOLDERS.len())]);
            random_file(&sample, &mut random, &name, long);
        }
        for number in 0..random.below(3) {
            let files = files_of(&sample);
            let folder = FOLDERS[random.below(2)];
            fs::create_dir_all(sample.path().join(folder)).unwrap();
            let name = format!("{folder}hard-{number}");
            sample.link(&files[random.below(files.len())], &name);
        }

        let mut store = Remembered::default();
        let count = 1 + random.below(3);
        let found = found_groups(&sample, &sample.scan(), &mut store, count);
        assert_eq!(found, reference(&sample), "seed {seed}");

        change(&sample, &mut random);
        let found = found_groups(&sample, &sample.scan(), &mut store, count);
        assert_eq!(found, reference(&sample), "seed {seed}, after changes");
    }
}

/// Some pairs, some groups that differ only in the middle, a hard link and short files.
fn mixed() -> Sample {
    let sample = Sample::new(&[]);
    for number in 0..40_u8 {
        let mut contents = bytes(number / 4, LONG);
        contents[LONG / 2] ^= number % 2;
        sample.add(&format!("long/{number}"), &contents);
        let short = bytes(number % 7, 100 + usize::from(number % 3));
        sample.add(&format!("short/{number}"), &short);
    }
    sample.link("long/0", "long/again");
    sample
}

#[test]
fn the_result_is_the_same_for_every_number_of_threads() {
    let sample = mixed();
    let scan = sample.scan();
    let [one, two, many] = [1, 2, 16].map(|count| {
        let cancel = CancelToken::default();
        let found =
            search_with(&scan, &threads(count), None::<&mut Store>, &cancel, |_| {}).unwrap();
        DuplicateReport {
            elapsed_ms: 0,
            ..described(&found, &scan)
        }
    });
    assert!(one.group_count > 10);
    assert_eq!(one, two);
    assert_eq!(one, many);
}

#[test]
fn a_second_search_reads_only_what_is_new() {
    let sample = mixed();
    let mut store = Remembered::default();
    let scan = sample.scan();
    let first = remembering(&scan, &mut store);
    let second = remembering(&scan, &mut store);
    assert!(first.read_bytes > 0);
    assert_eq!(second.read_bytes, 0);
    assert_eq!(
        described(&first, &scan).groups,
        described(&second, &scan).groups
    );

    rewrite(&sample.path().join("long/5"), &bytes(1, LONG));
    let third = remembering(&sample.scan(), &mut store);
    assert_eq!(third.read_bytes, ENDS + LONG as u64);
}

#[test]
fn the_database_saves_reading_the_same_files_again() {
    let sample = mixed();
    let data = Sample::new(&[]);
    let open = || Store::open(&data.path().join("reclaimfs.db")).unwrap();
    let scan = sample.scan();
    let first = remembering(&scan, &mut open());
    let second = remembering(&scan, &mut open());
    assert!(first.read_bytes > 0);
    assert_eq!(second.read_bytes, 0);
    assert!(first.store_problem.is_none() && second.store_problem.is_none());
    let groups = |found| described(found, &scan).groups;
    assert_eq!(groups(&first), groups(&second));

    rewrite(&sample.path().join("long/5"), &bytes(1, LONG));
    let third = remembering(&sample.scan(), &mut open());
    assert_eq!(third.read_bytes, ENDS + LONG as u64);
}

#[expect(
    clippy::disallowed_methods,
    reason = "changes a file that this test created"
)]
fn rewrite(path: &Path, contents: &[u8]) {
    let mut file = File::options().write(true).open(path).unwrap();
    file.set_len(0).unwrap();
    file.write_all(contents).unwrap();
}

#[test]
fn no_access_time_changes() {
    let sample = Sample::new(&[
        ("a", &bytes(1, LONG)),
        ("b", &bytes(1, LONG)),
        ("control", &bytes(1, LONG)),
    ]);
    let old = UNIX_EPOCH + Duration::from_secs(1_000_000);
    let accessed = |name: &str| fs::metadata(sample.path().join(name)).unwrap().atime();
    for name in ["a", "b", "control"] {
        let file = File::open(sample.path().join(name)).unwrap();
        #[expect(clippy::disallowed_methods, reason = "a file that this test created")]
        file.set_times(FileTimes::new().set_accessed(old)).unwrap();
    }
    fs::read(sample.path().join("control")).unwrap();
    if accessed("control") == 1_000_000 {
        let note = "skipped: this filesystem does not record access times";
        writeln!(io::stderr(), "{note}").unwrap();
        return;
    }
    let scan = sample.scan();
    let found = remembering(&scan, &mut Remembered::default());
    assert_eq!(found.groups.len(), 1);
    assert_eq!((accessed("a"), accessed("b")), (1_000_000, 1_000_000));
}

/// What can happen to `left/a` after the scan.
const CHANGES: [&str; 10] = [
    "grows",
    "shrinks",
    "is replaced by another file",
    "becomes a symlink",
    "becomes a named pipe",
    "becomes a folder",
    "vanishes",
    "gets another name",
    "has a symlink in place of its folder",
    "has a symlink to the other folder in place of its folder",
];

#[expect(
    clippy::disallowed_methods,
    reason = "changes files that this test created"
)]
fn make(change: &str, root: &Path) {
    let file = root.join("left/a");
    let contents = fs::read(&file).unwrap();
    let remove = || fs::remove_file(&file).unwrap();
    match change {
        "grows" => rewrite(&file, &[&contents[..], b"more"].concat()),
        "shrinks" => rewrite(&file, &contents[1..]),
        "is replaced by another file" => {
            // The old one stays open, so that the new one cannot get its inode.
            let old = File::open(&file).unwrap();
            remove();
            let mut new = File::create_new(&file).unwrap();
            new.write_all(&contents).unwrap();
            new.set_times(FileTimes::new().set_modified(UNIX_EPOCH))
                .unwrap();
            drop(old);
        }
        "becomes a symlink" => {
            remove();
            symlink(root.join("right/a"), &file).unwrap();
        }
        "becomes a named pipe" => {
            remove();
            let mode = rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR;
            rustix::fs::mkfifoat(rustix::fs::CWD, &file, mode).unwrap();
        }
        "becomes a folder" => {
            remove();
            fs::create_dir(&file).unwrap();
        }
        "vanishes" => remove(),
        "gets another name" => fs::hard_link(&file, root.join("name")).unwrap(),
        "has a symlink in place of its folder" => {
            fs::rename(root.join("left"), root.join("moved")).unwrap();
            symlink(root.join("moved"), root.join("left")).unwrap();
        }
        _ => {
            fs::rename(root.join("left"), root.join("moved")).unwrap();
            symlink(root.join("right"), root.join("left")).unwrap();
        }
    }
}

#[test]
fn a_file_that_is_no_longer_what_the_scan_saw_is_in_no_group() {
    for change in CHANGES {
        // Before the search, and while it runs: after it looked at the files, before it reads them.
        for while_searching in [false, true] {
            // A new name, or a folder that moved, does not change the file that is then read.
            let same_file =
                change == "gets another name" || change == "has a symlink in place of its folder";
            if while_searching && same_file {
                continue;
            }
            let contents = bytes(1, LONG);
            let sample = Sample::new(&[("left/a", &contents), ("right/a", &contents)]);
            let scan = sample.scan();
            let mut store = Remembered::default();
            let root = sample.path().to_path_buf();
            if while_searching {
                let later = Box::new(move || make(change, &root));
                *store.at_look_up.borrow_mut() = Some(later);
            } else {
                make(change, &root);
            }
            let found = remembering(&scan, &mut store);
            let what = format!("{change}, while searching: {while_searching}");
            assert_eq!(found.groups.len(), 0, "{what}");
            // Two paths can lead to one file now, and then neither counts.
            let both = change.starts_with("has a symlink to") && !while_searching;
            assert!(found.changed_count >= 1, "{what}");
            assert!(found.changed_count <= if both { 2 } else { 1 }, "{what}");
            assert_eq!(found.unreadable_count, 0, "{what}");
        }
    }
}

#[test]
fn a_file_that_cannot_be_read_is_counted() {
    let contents = bytes(1, LONG);
    let sample = Sample::new(&[("a", &contents), ("b", &contents), ("c", &contents)]);
    let locked = sample.path().join("a");
    #[expect(clippy::disallowed_methods, reason = "a file that this test created")]
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    if File::open(&locked).is_ok() {
        // Root reads everything.
        return;
    }
    let scan = sample.scan();
    let found = remembering(&scan, &mut Remembered::default());
    assert_eq!((found.unreadable_count, found.changed_count), (1, 0));
    assert_eq!(found.groups[0].copies.len(), 2);
}

#[test]
fn a_cancelled_search_is_remembered_and_the_next_one_reads_the_rest() {
    let sample = Sample::new(&[]);
    for number in 0..200_u8 {
        sample.add(&number.to_string(), &bytes(number / 2, LONG));
    }
    let scan = sample.scan();
    let everything = remembering(&scan, &mut Remembered::default()).read_bytes;
    // `None` cancels before the search starts.
    for step in [None, Some(SearchStep::Comparing), Some(SearchStep::Reading)] {
        let mut store = Remembered::default();
        let cancel = CancelToken::default();
        if step.is_none() {
            cancel.cancel();
        }
        let result = search_with(&scan, &threads(1), Some(&mut store), &cancel, |progress| {
            if Some(progress.step) == step && progress.done_files > 0 {
                cancel.cancel();
            }
        });
        assert!(matches!(result, Err(SearchError::Cancelled)), "{step:?}");

        let whole = |digests: &Digests| digests.whole.is_some();
        let read: u64 = store
            .files
            .values()
            .map(|(_, digests)| ENDS + if whole(digests) { LONG as u64 } else { 0 })
            .sum();
        assert_eq!(read > 0, step.is_some(), "{step:?}");
        let any_whole = store.files.values().any(|(_, digests)| whole(digests));
        assert_eq!(any_whole, step == Some(SearchStep::Reading), "{step:?}");

        let next = remembering(&scan, &mut store);
        assert_eq!(next.read_bytes, everything - read, "{step:?}");
        assert_eq!(next.groups.len(), 100);
    }
}

#[test]
fn a_store_that_fails_is_not_used_again_and_the_search_goes_on() {
    let sample = mixed();
    let scan = sample.scan();
    let expected = remembering(&scan, &mut Remembered::default());
    for (fails_to_look_up, calls) in [(true, 1), (false, 2)] {
        let mut store = Remembered {
            fails_to_look_up,
            fails_to_remember: !fails_to_look_up,
            ..Remembered::default()
        };
        let found = remembering(&scan, &mut store);
        assert_eq!(*store.calls.borrow(), calls);
        assert!(described(&found, &scan).store_problem.is_some());
        assert_eq!(
            described(&found, &scan).groups,
            described(&expected, &scan).groups
        );
    }
}

#[test]
fn names_that_are_not_utf8_are_compared_like_any_other() {
    let sample = Sample::new(&[]);
    for name in [&b"caf\xe9"[..], b"caf\xea"] {
        let path = sample.path().join(OsStr::from_bytes(name));
        File::create_new(path)
            .unwrap()
            .write_all(&bytes(1, LONG))
            .unwrap();
    }
    let scan = sample.scan();
    let found = remembering(&scan, &mut Remembered::default());
    assert_eq!(found.groups[0].copies.len(), 2);
    assert_eq!((found.changed_count, found.unreadable_count), (0, 0));
}

/// All reports of one search.
fn reports(scan: &Scan, store: &mut Remembered) -> Vec<SearchProgress> {
    let mut reports = Vec::new();
    let cancel = CancelToken::default();
    search_with(scan, &threads(2), Some(store), &cancel, |progress| {
        reports.push(progress);
    })
    .unwrap();
    reports
}

#[test]
fn each_step_reports_from_its_start_until_everything_is_done() {
    let sample = mixed();
    sample.add("alone", &bytes(1, 12_345));
    let scan = sample.scan();
    let mut store = Remembered::default();
    for search in ["first", "second"] {
        let reports = reports(&scan, &mut store);
        let steps: Vec<_> = reports.chunk_by(|a, b| a.step == b.step).collect();
        assert_eq!(steps.len(), 2, "{search}");
        for step in steps {
            let grows = step.windows(2).all(|pair| {
                pair[0].done_files <= pair[1].done_files && pair[0].done_bytes <= pair[1].done_bytes
            });
            assert!(grows, "{search}: {step:?}");
            let last = step[step.len() - 1];
            assert_eq!(last.done_files, last.total_files, "{search}");
            assert_eq!(last.done_bytes, last.total_bytes, "{search}");
        }
    }
    // Nothing to read at all: each step still reports.
    let empty = Sample::new(&[]);
    let steps: Vec<_> = reports(&empty.scan(), &mut store)
        .iter()
        .map(|report| (report.step, report.total_files))
        .collect();
    assert_eq!(
        steps,
        [(SearchStep::Comparing, 0), (SearchStep::Reading, 0)]
    );
}

#[test]
fn progress_grows_while_large_files_are_read() {
    let contents = bytes(1, 24 << 20);
    let sample = Sample::new(&[("a", &contents), ("b", &contents)]);
    let scan = sample.scan();
    let reports = reports(&scan, &mut Remembered::default());
    assert!(reports.iter().any(|report| {
        report.step == SearchStep::Reading
            && report.done_files == 0
            && report.done_bytes > 0
            && report.done_bytes < report.total_bytes
    }));
}

#[test]
fn where_files_can_share_blocks_the_copies_are_looked_at_one_more_time() {
    let contents = bytes(1, LONG);
    let sample = Sample::new(&[("a", &contents), ("b", &contents)]);
    let mut scan = sample.scan();
    scan.file_system = Some("btrfs".to_owned());
    let found = remembering(&scan, &mut Remembered::default());
    assert_eq!(found.groups[0].copies.len(), 2);
    assert_eq!((found.changed_count, found.unreadable_count), (0, 0));
}
