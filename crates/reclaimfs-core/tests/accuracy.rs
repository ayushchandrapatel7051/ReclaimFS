//! The reference walker has to equal GNU `du`, and `scan::scan` has to equal the reference walker,
//! entry by entry.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use common::{Fixture, Measured, Reference, Totals, Tree, du, walk};
use reclaimfs_core::scan::{self, CancelToken, Scan, ScanOptions};
use reclaimfs_core::tree::NodeRef;

/// Builds a fixture and returns it with the three answers.
fn measure(fixture: Fixture) -> (Tree, Totals, Reference, Scan) {
    let tree = Tree::build(fixture);
    let totals = du(tree.root(), fixture == Fixture::Unreadable);
    let reference = walk(tree.root());
    let scan = scan::scan(
        tree.root(),
        &ScanOptions::default(),
        &CancelToken::default(),
        |_| {},
    )
    .unwrap();
    (tree, totals, reference, scan)
}

fn check(fixture: Fixture) {
    let (tree, totals, reference, scan) = measure(fixture);

    let root = &reference.entries[tree.root()];
    assert_eq!(
        (root.allocated_bytes, root.apparent_bytes),
        (totals.allocated_bytes, totals.apparent_bytes),
        "the reference walker differs from {}",
        totals.version
    );

    let mut entries = BTreeMap::new();
    for node in scan.tree.nodes() {
        assert_eq!(node.boundary(), None, "{}", node.path().display());
        let measured = Measured {
            kind: node.kind(),
            allocated_bytes: node.allocated_bytes(),
            apparent_bytes: node.apparent_bytes(),
            file_count: node.file_count(),
            complete: node.is_complete(),
        };
        let path = node.path();
        assert!(
            entries.insert(path.clone(), measured).is_none(),
            "{} is in the tree twice",
            path.display()
        );
    }
    assert_same_entries(&entries, &reference.entries);

    let marked: BTreeSet<PathBuf> = scan
        .tree
        .nodes()
        .filter(|node| node.is_unreadable())
        .map(NodeRef::path)
        .collect();
    assert_eq!(marked, reference.unreadable);
    let listed: BTreeSet<PathBuf> = scan
        .unreadable
        .iter()
        .map(|&(id, _)| scan.tree.node(id).path())
        .collect();
    assert_eq!(listed, reference.unreadable);
    assert_eq!(scan.vanished_count, 0);
}

/// Names the first differences. Printing both maps would be useless for a large tree.
fn assert_same_entries(
    scanned: &BTreeMap<PathBuf, Measured>,
    expected: &BTreeMap<PathBuf, Measured>,
) {
    let paths: BTreeSet<_> = scanned.keys().chain(expected.keys()).collect();
    let differences: Vec<_> = paths
        .into_iter()
        .filter(|&path| scanned.get(path) != expected.get(path))
        .map(|path| (path, scanned.get(path), expected.get(path)))
        .collect();
    assert!(
        differences.is_empty(),
        "{} entries differ, the first as (path, scanned, expected): {:#?}",
        differences.len(),
        &differences[..differences.len().min(5)]
    );
}

#[test]
fn plain() {
    check(Fixture::Plain);
}

#[test]
fn hard_links() {
    check(Fixture::HardLinks);
}

#[test]
fn sparse() {
    check(Fixture::Sparse);
}

#[test]
fn symlinks() {
    check(Fixture::Symlinks);
}

#[test]
fn unreadable() {
    check(Fixture::Unreadable);
}

#[test]
fn odd_names() {
    check(Fixture::OddNames);
}

#[test]
fn special() {
    check(Fixture::Special);
}

#[test]
fn wide() {
    check(Fixture::Wide);
}

/// Paths beyond 4,096 bytes cannot be opened by name. The reference walker has to say that its total is
/// incomplete. The scanner may do the same, or reach everything and equal `du`.
#[test]
fn deep() {
    let (tree, totals, reference, scan) = measure(Fixture::Deep);

    let root = &reference.entries[tree.root()];
    assert!(!root.complete);
    assert!(!reference.unreadable.is_empty());
    assert!(
        root.allocated_bytes < totals.allocated_bytes,
        "the walker reports {} of {} bytes, {}",
        root.allocated_bytes,
        totals.allocated_bytes,
        totals.version
    );

    let scanned = scan.tree.root();
    if scanned.is_complete() {
        assert_eq!(
            (scanned.allocated_bytes(), scanned.apparent_bytes()),
            (totals.allocated_bytes, totals.apparent_bytes),
            "a total reported as complete differs from {}",
            totals.version
        );
    } else {
        assert!(!scan.unreadable.is_empty());
        assert!(scanned.allocated_bytes() <= totals.allocated_bytes);
    }
}
