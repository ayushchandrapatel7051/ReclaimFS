//! Real directories that are scanned, saved, changed, scanned again and compared.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use common::Tree;
use reclaimfs_core::scan::{self, CancelToken, Scan, ScanOptions};
use reclaimfs_core::snapshots::{
    self, Difference, FileChanges, Growth, SnapshotError, SnapshotId, compare,
};
use reclaimfs_core::store::Store;

const KIB: usize = 1024;
const MIB: usize = 1024 * 1024;
const DAY: i64 = 86_400;

fn scanned(root: &Path, options: &ScanOptions) -> Scan {
    scan::scan(root, options, &CancelToken::default(), |_| {}).unwrap()
}

/// The database lies next to the scanned directory, so the tree removes it too.
fn store(tree: &Tree) -> Store {
    Store::open(&tree.root().parent().unwrap().join("data/reclaimfs.db")).unwrap()
}

fn save(store: &mut Store, root: &Path, options: &ScanOptions, now: i64) -> SnapshotId {
    snapshots::save(store, &scanned(root, options), now).unwrap()
}

fn short(root: &Path, path: &Path) -> String {
    let root = fs::canonicalize(root).unwrap();
    path.strip_prefix(root).unwrap().display().to_string()
}

fn growths(root: &Path, growths: &[Growth]) -> Vec<String> {
    let mut paths: Vec<String> = growths
        .iter()
        .map(|growth| short(root, &growth.path))
        .collect();
    paths.sort();
    paths
}

fn files(root: &Path, changes: &FileChanges) -> Vec<String> {
    changes
        .files
        .iter()
        .map(|file| short(root, &file.path))
        .collect()
}

#[test]
fn an_unchanged_directory_shows_no_change() {
    let tree = Tree::new("unchanged");
    for directory in ["web-app/logs", "web-app/build", "ml-lab"] {
        tree.directory(directory);
    }
    tree.file("web-app/logs/app.log", 17 * MIB);
    tree.file("web-app/build/bundle", 2 * MIB);
    tree.file("ml-lab/model.bin", 20 * MIB);
    tree.file("notes", 10 * KIB);
    tree.hard_link("ml-lab/model.bin", "web-app/model.bin");

    let mut store = store(&tree);
    let options = ScanOptions::default();
    let first = save(&mut store, tree.root(), &options, 0);
    let second = save(&mut store, tree.root(), &options, DAY);
    let comparison = compare(&store, first, second).unwrap();

    assert_eq!((comparison.grown_bytes, comparison.shrunk_bytes), (0, 0));
    assert_eq!(comparison.grown, []);
    assert_eq!(comparison.shrunk, []);
    assert_eq!(comparison.new_files, FileChanges::default());
    assert_eq!(comparison.deleted_files, FileChanges::default());
    assert_eq!(comparison.moved_count, 0);
    assert_eq!(comparison.moved_files, []);
    assert_eq!(comparison.growing_logs, []);
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "changes files in the directory that this test created"
)]
fn a_comparison_names_exactly_what_happened() {
    let tree = Tree::new("changed");
    for directory in ["keep", "downloads", "archive", "build", "srv/logs"] {
        tree.directory(directory);
    }
    tree.file("keep/old-video", 20 * MIB);
    tree.file("downloads/image.iso", 24 * MIB);
    tree.file("srv/logs/app.log", 17 * MIB);
    for number in 0..20 {
        tree.file(format!("build/{number}"), 100 * KIB);
    }

    let mut store = store(&tree);
    let options = ScanOptions::default();
    let first = save(&mut store, tree.root(), &options, 0);

    let root = tree.root();
    tree.directory("media");
    tree.file("media/new.bin", 20 * MIB);
    fs::remove_file(root.join("keep/old-video")).unwrap();
    fs::rename(
        root.join("downloads/image.iso"),
        root.join("archive/image.iso"),
    )
    .unwrap();
    for number in 20..52 {
        tree.file(format!("build/{number}"), 100 * KIB);
    }
    let mut log = OpenOptions::new()
        .append(true)
        .open(root.join("srv/logs/app.log"))
        .unwrap();
    log.write_all(&vec![1; 13 * MIB]).unwrap();
    log.sync_all().unwrap();
    let second = save(&mut store, root, &options, DAY);

    let comparison = compare(&store, first, second).unwrap();
    assert_eq!(comparison, compare(&store, second, first).unwrap());
    assert_eq!(comparison.before.id, first);

    assert_eq!(
        growths(root, &comparison.grown),
        ["build", "media/new.bin", "srv/logs/app.log"]
    );
    assert_eq!(growths(root, &comparison.shrunk), ["keep/old-video"]);
    assert_eq!(files(root, &comparison.new_files), ["media/new.bin"]);
    assert_eq!(files(root, &comparison.deleted_files), ["keep/old-video"]);
    let moved: Vec<(String, String)> = comparison
        .moved_files
        .iter()
        .map(|file| (short(root, &file.from), short(root, &file.to)))
        .collect();
    assert_eq!(
        moved,
        [("downloads/image.iso".into(), "archive/image.iso".into())]
    );
    let logs: Vec<(String, u64)> = comparison
        .growing_logs
        .iter()
        .map(|log| (short(root, &log.path), log.bytes_per_day))
        .collect();
    assert_eq!(logs, [("srv/logs/app.log".into(), 13 * MIB as u64)]);
}

#[test]
fn only_scans_of_one_series_compare() {
    let tree = Tree::new("series");
    tree.directory("web-app");
    tree.file("web-app/bundle", 2 * MIB);
    let mut store = store(&tree);
    let all = ScanOptions::default();
    let less = ScanOptions {
        excluded: vec![PathBuf::from(tree.root()).join("web-app")],
        ..ScanOptions::default()
    };
    let whole = save(&mut store, tree.root(), &all, 0);
    let part = save(&mut store, &tree.root().join("web-app"), &all, 1);
    let left_out = save(&mut store, tree.root(), &less, 2);

    let difference = |other| match compare(&store, whole, other) {
        Err(SnapshotError::NotComparable(_, _, difference)) => difference,
        result => panic!("{result:?}"),
    };
    assert_eq!(difference(part), Difference::Root);
    assert_eq!(difference(left_out), Difference::LeftOut);

    let unknown: SnapshotId = "999".parse().unwrap();
    for (a, b) in [(whole, unknown), (unknown, whole)] {
        assert!(matches!(
            compare(&store, a, b),
            Err(SnapshotError::Unknown(id)) if id == unknown
        ));
    }
}
