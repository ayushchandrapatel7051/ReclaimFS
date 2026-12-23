//! The files that may have a copy, as far as the scan can tell.

use std::collections::HashSet;

use crate::scan::Scan;
use crate::tree::{Kind, NodeId};

/// A file with the same length as another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Candidate {
    pub(super) file: NodeId,
    /// Length in bytes.
    pub(super) length: u64,
}

/// What a search has to look at, and what it leaves out.
#[derive(Debug, Default)]
pub(super) struct Candidates {
    /// The longest first. Every length occurs at least twice.
    pub(super) files: Vec<Candidate>,
    /// Disk space of the folders that were left out.
    pub(super) left_out_bytes: u64,
}

/// Collects the files from `min_bytes` on that have the same length as another one. A file with several
/// names appears once.
///
/// `managed` are the folders that belong to programs. What is in them is left out, and so is a file that
/// has one of its names there. A file that uses no space is left out as well, since it frees none.
pub(super) fn collect(scan: &Scan, managed: &[NodeId], min_bytes: u64) -> Candidates {
    let mut inside: HashSet<NodeId> = managed.iter().copied().collect();
    let mut left_out_bytes: u64 = 0;
    let mut linked_inside = HashSet::new();
    let mut files = Vec::new();
    // Directories come before their contents.
    for node in scan.tree.nodes() {
        let parent_is_inside = node
            .parent()
            .is_some_and(|parent| inside.contains(&parent.id()));
        if parent_is_inside || inside.contains(&node.id()) {
            if !parent_is_inside {
                left_out_bytes = left_out_bytes.saturating_add(node.allocated_bytes());
            }
            if node.kind() == Kind::Directory {
                inside.insert(node.id());
            }
            linked_inside.extend(node.linked_file().map(|file| file.number));
            continue;
        }
        if node.kind() == Kind::File
            && node.boundary().is_none()
            && !node.is_counted_elsewhere()
            && node.allocated_bytes() > 0
            && node.apparent_bytes() >= min_bytes
        {
            files.push(Candidate {
                file: node.id(),
                length: node.apparent_bytes(),
            });
        }
    }

    files.retain(|candidate| {
        let linked = scan.tree.node(candidate.file).linked_file();
        !linked.is_some_and(|file| linked_inside.contains(&file.number))
    });
    files.sort_unstable_by_key(|candidate| (std::cmp::Reverse(candidate.length), candidate.file));
    // Sorted, so files of one length are next to each other. This needs no memory besides.
    let mut kept = 0;
    let mut start = 0;
    while start < files.len() {
        let length = files[start].length;
        let count = files[start..]
            .iter()
            .take_while(|f| f.length == length)
            .count();
        if count > 1 {
            files.copy_within(start..start + count, kept);
            kept += count;
        }
        start += count;
    }
    files.truncate(kept);
    files.shrink_to_fit();
    Candidates {
        files,
        left_out_bytes,
    }
}
