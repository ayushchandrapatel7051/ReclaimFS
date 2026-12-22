//! The same directory always gives the same tree, however many threads read it.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use common::Tree;
use reclaimfs_core::scan::{self, CancelToken, ScanOptions};
use reclaimfs_core::tree::{Boundary, Kind};

const GROUPS: usize = 20;
const DIRECTORIES_PER_GROUP: usize = 15;
const LINKED_FILES: usize = 30;
const NAMES_PER_FILE: usize = 40;
const RUNS: usize = 10;

/// Everything a scan says about one entry.
#[derive(Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one field for each flag that a node reports"
)]
struct Line {
    path: PathBuf,
    kind: Kind,
    allocated_bytes: u64,
    apparent_bytes: u64,
    file_count: u32,
    boundary: Option<Boundary>,
    is_hard_linked: bool,
    is_counted_elsewhere: bool,
    is_unreadable: bool,
    is_complete: bool,
}

fn directory(number: usize) -> PathBuf {
    let number = number % (GROUPS * DIRECTORIES_PER_GROUP);
    PathBuf::from(format!(
        "group-{:02}/directory-{:02}",
        number / DIRECTORIES_PER_GROUP,
        number % DIRECTORIES_PER_GROUP
    ))
}

/// A few hundred directories, and files with names in many of them. Whichever thread finds a name
/// first, the size has to end up on the same one.
fn many_links() -> Tree {
    let tree = Tree::new("determinism");
    for number in 0..GROUPS * DIRECTORIES_PER_GROUP {
        tree.directory(directory(number));
        tree.file(directory(number).join("own"), 0);
    }
    for file in 0..LINKED_FILES {
        let original = directory(file * 7).join(format!("linked-{file:02}"));
        tree.file(&original, 4096 * (file % 3 + 1));
        for link in 1..NAMES_PER_FILE {
            // A step that shares no factor with the number of directories spreads the names.
            let name = directory(file * 7 + link * 67).join(format!("link-{file:02}-{link:02}"));
            tree.hard_link(&original, name);
        }
    }
    tree
}

fn flatten(root: &Path, threads: usize) -> Vec<Line> {
    let options = ScanOptions {
        threads: NonZeroUsize::new(threads),
        ..ScanOptions::default()
    };
    let scan = scan::scan(root, &options, &CancelToken::default(), |_| {}).unwrap();
    let mut lines: Vec<_> = scan
        .tree
        .nodes()
        .map(|node| Line {
            path: node.path(),
            kind: node.kind(),
            allocated_bytes: node.allocated_bytes(),
            apparent_bytes: node.apparent_bytes(),
            file_count: node.file_count(),
            boundary: node.boundary(),
            is_hard_linked: node.is_hard_linked(),
            is_counted_elsewhere: node.is_counted_elsewhere(),
            is_unreadable: node.is_unreadable(),
            is_complete: node.is_complete(),
        })
        .collect();
    lines.sort_by(|a, b| a.path.cmp(&b.path));
    lines
}

#[test]
fn every_thread_count_and_every_run_give_the_same_tree() {
    let tree = many_links();
    let first = flatten(tree.root(), 1);

    let directories = 1 + GROUPS + GROUPS * DIRECTORIES_PER_GROUP;
    let files = GROUPS * DIRECTORIES_PER_GROUP + LINKED_FILES * NAMES_PER_FILE;
    assert_eq!(first.len(), directories + files);
    let counted_elsewhere = first.iter().filter(|line| line.is_counted_elsewhere);
    assert_eq!(
        counted_elsewhere.count(),
        LINKED_FILES * (NAMES_PER_FILE - 1)
    );

    for threads in [1, 2, 8, 16] {
        for run in 0..RUNS {
            let lines = flatten(tree.root(), threads);
            assert_eq!(lines.len(), first.len(), "{threads} threads, run {run}");
            let difference = lines.iter().zip(&first).find(|(a, b)| a != b);
            assert_eq!(difference, None, "{threads} threads, run {run}");
        }
    }
}
