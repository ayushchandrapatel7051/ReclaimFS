//! The largest files of a scan, wherever they are.

use std::cmp::Ordering;
use std::path::PathBuf;

use serde::Serialize;

use crate::scan::Scan;
use crate::tree::{Kind, NodeId, NodeRef};

/// The files of a scan from a chosen size on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LargeFiles {
    /// How many files are that large. `files` can hold fewer of them.
    pub count: usize,
    /// Disk space that all of them use together.
    pub allocated_bytes: u64,
    /// The files, largest first.
    pub files: Vec<LargeFile>,
}

/// One of the [`LargeFiles`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LargeFile {
    /// Identifies the file in its scan.
    pub id: NodeId,
    /// Identifies the directory that holds it.
    pub directory: NodeId,
    /// The whole path, for display only.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub path: PathBuf,
    /// Disk space in use.
    pub allocated_bytes: u64,
    /// Length of the file.
    pub apparent_bytes: u64,
    /// When the content last changed, in Unix seconds.
    pub modified: i64,
    /// Whether the file has more than one hard link. Its space is free only when all are removed.
    pub hard_linked: bool,
}

/// Finds the files that use at least `min_bytes` of disk space, largest first, and describes the first
/// `limit` of them. Files of the same size are sorted by path. A file with several hard links appears
/// once.
#[must_use]
pub fn large_files(scan: &Scan, min_bytes: u64, limit: usize) -> LargeFiles {
    let mut found: Vec<_> = scan
        .tree
        .nodes()
        .filter(|node| {
            node.kind() == Kind::File
                && node.boundary().is_none()
                && !node.is_counted_elsewhere()
                && node.allocated_bytes() >= min_bytes
        })
        .collect();
    let count = found.len();
    let allocated_bytes = found.iter().fold(0, |sum: u64, node| {
        sum.saturating_add(node.allocated_bytes())
    });

    let order = |a: &NodeRef<'_>, b: &NodeRef<'_>| {
        b.allocated_bytes()
            .cmp(&a.allocated_bytes())
            .then_with(|| by_path(*a, *b))
    };
    // Sorting only the files that are described is much faster than sorting all that were found.
    if limit < count {
        found.select_nth_unstable_by(limit, order);
        found.truncate(limit);
    }
    found.sort_unstable_by(order);

    LargeFiles {
        count,
        allocated_bytes,
        files: found
            .into_iter()
            .map(|node| LargeFile {
                id: node.id(),
                directory: node.parent().map_or(NodeId::ROOT, NodeRef::id),
                path: node.path(),
                allocated_bytes: node.allocated_bytes(),
                apparent_bytes: node.apparent_bytes(),
                modified: node.modified(),
                hard_linked: node.is_hard_linked(),
            })
            .collect(),
    }
}

/// Orders two files the way their paths compare. Many files can have the same size, and building the
/// paths of all of them would take longer than everything else.
pub(crate) fn by_path(mut a: NodeRef<'_>, mut b: NodeRef<'_>) -> Ordering {
    let parent = |node: NodeRef<'_>| node.parent().map(NodeRef::id);
    // Files of one directory need only their names.
    if parent(a) != parent(b) {
        let depth =
            |node: NodeRef<'_>| std::iter::successors(node.parent(), |up| up.parent()).count();
        let (depth_a, depth_b) = (depth(a), depth(b));
        for _ in depth_b..depth_a {
            a = a.parent().unwrap_or(a);
        }
        for _ in depth_a..depth_b {
            b = b.parent().unwrap_or(b);
        }
        while parent(a) != parent(b) {
            a = a.parent().unwrap_or(a);
            b = b.parent().unwrap_or(b);
        }
    }
    // A file is never inside another one, so these are two entries of one directory by now.
    a.name().cmp(b.name())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::super::testing::{Fixture, entry};
    use super::*;
    use crate::scan::Entry;

    fn paths(found: &LargeFiles) -> Vec<&str> {
        found
            .files
            .iter()
            .map(|file| file.path.to_str().unwrap())
            .collect()
    }

    #[test]
    fn the_largest_files_come_first_wherever_they_are() {
        let mut fixture = Fixture::new();
        let models = fixture.directory(NodeId::ROOT, "models");
        fixture.file(NodeId::ROOT, "notes", 1);
        fixture.file(NodeId::ROOT, "video", 5);
        let largest = fixture.file(models, "llama", 9);
        let scan = fixture.finish();

        let found = large_files(&scan, 5, 1);
        // The limit on the size is inclusive, and the totals cover files that are not listed.
        assert_eq!((found.count, found.allocated_bytes), (2, 14));
        assert_eq!(found.files.len(), 1);
        assert_eq!(
            (found.files[0].id, found.files[0].directory),
            (largest, models)
        );
        assert_eq!(found.files[0].path, PathBuf::from("/data/models/llama"));

        let none = large_files(&scan, 5, 0);
        assert_eq!((none.count, none.allocated_bytes), (2, 14));
        assert_eq!(none.files, []);
    }

    #[test]
    fn files_of_the_same_size_are_sorted_by_path() {
        let mut fixture = Fixture::new();
        // Component by component `a/x` sorts before `a-b`. Byte by byte it would be the other way.
        let a = fixture.directory(NodeId::ROOT, "a");
        let deeper = fixture.directory(a, "c");
        let z = fixture.directory(NodeId::ROOT, "z");
        fixture.file(z, "first-by-name", 4);
        fixture.file(NodeId::ROOT, "a-b", 4);
        fixture.file(a, "x", 4);
        fixture.file(deeper, "y", 4);
        fixture.file(a, "b", 4);
        fixture.file(NodeId::ROOT, "larger", 5);
        let scan = fixture.finish();

        let expected = [
            "/data/larger",
            "/data/a/b",
            "/data/a/c/y",
            "/data/a/x",
            "/data/a-b",
            "/data/z/first-by-name",
        ];
        for limit in 0..=expected.len() + 1 {
            let found = large_files(&scan, 0, limit);
            assert_eq!(paths(&found), expected[..limit.min(expected.len())]);
            assert_eq!((found.count, found.allocated_bytes), (6, 25));
        }
    }

    #[test]
    fn a_hard_linked_file_appears_once_and_is_marked() {
        let mut fixture = Fixture::new();
        let linked = Entry {
            inode: 7,
            links: 2,
            ..entry(Kind::File, 8)
        };
        fixture.add(NodeId::ROOT, OsStr::new("second"), &linked);
        fixture.add(NodeId::ROOT, OsStr::new("first"), &linked);
        fixture.file(NodeId::ROOT, "single", 1);
        let scan = fixture.finish();

        let found = large_files(&scan, 0, 10);
        assert_eq!(paths(&found), ["/data/first", "/data/single"]);
        assert_eq!((found.count, found.allocated_bytes), (2, 9));
        assert!(found.files[0].hard_linked);
        assert!(!found.files[1].hard_linked);
    }

    #[test]
    fn only_measured_files_are_listed() {
        let mut fixture = Fixture::new();
        let directory = fixture.directory(NodeId::ROOT, "directory");
        for (name, kind) in [("symlink", Kind::Symlink), ("pipe", Kind::Other)] {
            fixture.add(directory, OsStr::new(name), &entry(kind, 5));
        }
        // Its size is unknown, so it is not a file of 0 bytes.
        fixture.excluded_file(directory, "excluded");
        fixture.file(directory, "empty", 0);
        let scan = fixture.finish();

        let found = large_files(&scan, 0, 10);
        assert_eq!(paths(&found), ["/data/directory/empty"]);
        assert_eq!(found.count, 1);
    }

    #[test]
    fn the_total_stops_at_the_largest_number() {
        let mut fixture = Fixture::new();
        fixture.file(NodeId::ROOT, "a", u64::MAX - 1);
        fixture.file(NodeId::ROOT, "b", u64::MAX - 1);
        let scan = fixture.finish();

        assert_eq!(large_files(&scan, 0, 0).allocated_bytes, u64::MAX);
    }
}
