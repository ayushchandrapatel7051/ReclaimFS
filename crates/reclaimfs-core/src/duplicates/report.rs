//! What a search found in a form that can be shown, printed or sent to the user interface.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::detect::Reclaimable;
use crate::explore::by_path;
use crate::scan::Scan;
use crate::tree::{NodeId, NodeRef};

use super::extents::Rest;
use super::savings::{self, Removal};
use super::{Duplicates, Group, OneCopy};

/// What a search found. Paths are for display only: bytes that are not valid UTF-8 are replaced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DuplicateReport {
    /// Files that are shorter than this were left out.
    pub min_bytes: u64,
    /// How many groups there are. `groups` can hold fewer of them.
    pub group_count: usize,
    /// How many files all groups have together.
    pub file_count: usize,
    /// What the filesystem gets back if only one file of each group stays, whichever it is.
    pub reclaimable: Reclaimable,
    /// The groups that were asked for. Those that free the most come first.
    pub groups: Vec<DuplicateGroup>,
    /// Disk space of folders that belong to programs. Their files were not compared.
    pub left_out_bytes: u64,
    /// Files that could not be read. Copies of them can be missing here.
    pub unreadable_count: u64,
    /// Files that are no longer as the scan saw them. They were not compared.
    pub changed_count: u64,
    /// How much was read to find this out.
    pub read_bytes: u64,
    /// How long the search took, in milliseconds.
    pub elapsed_ms: u64,
    /// Why the next search cannot do without reading the same files again, for display. `None` if it
    /// can.
    pub store_problem: Option<String>,
}

/// Files with the same content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    /// Length of each file.
    pub apparent_bytes: u64,
    /// What the filesystem gets back if only one of them stays, whichever it is. Files that have to
    /// stay do not count.
    pub reclaimable: Reclaimable,
    /// How many files there are. `files` can hold fewer of them.
    pub file_count: usize,
    /// The files, sorted by path.
    pub files: Vec<DuplicateFile>,
}

/// One file of a [`DuplicateGroup`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DuplicateFile {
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
    /// When the content last changed, in Unix seconds.
    pub modified: i64,
    /// The whole paths of its other names in the scanned directory, for display only. The file is gone
    /// only when all of its names are.
    #[serde(serialize_with = "crate::lossy::serialize_all")]
    #[cfg_attr(feature = "typescript", ts(type = "string[]"))]
    pub other_names: Vec<PathBuf>,
    /// How many of them there are. `other_names` can hold fewer.
    pub other_name_count: usize,
    /// How many names it has outside of the scanned directory. As long as there is one, removing the
    /// file here frees nothing.
    pub outside_name_count: u64,
    /// Whether it shares disk space with another file, such as a copy that was made with `cp`.
    pub shares_space: bool,
    /// Why it has to stay. `None` if it may be removed.
    pub protected: Option<Protection>,
}

/// Why a file has to stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Protection {
    /// The user chose to keep what is in its folder.
    Kept,
    /// It belongs to another user.
    OtherUser,
}

/// How much of a result a report lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Listed {
    /// How many groups to skip.
    pub offset: usize,
    /// The most groups.
    pub groups: usize,
    /// The most files of each group, and the most other names of each file.
    pub files: usize,
}

impl Duplicates {
    /// Describes the result. `scan` is the one that was searched, and `keep` are the folders in which
    /// nothing may be suggested for removal, because the user said so.
    #[must_use]
    pub fn report(&self, scan: &Scan, keep: &[PathBuf], listed: Listed) -> DuplicateReport {
        let kept = Kept::new(scan, keep);
        let mut groups: Vec<_> = self
            .groups
            .iter()
            .map(|group| (group, kept.reclaimable(scan, group)))
            .collect();
        let certain = |amount: Reclaimable| Reverse(amount.bytes().unwrap_or(0));
        groups.sort_unstable_by(|(a, freed_a), (b, freed_b)| {
            (certain(*freed_a), Reverse(a.length))
                .cmp(&(certain(*freed_b), Reverse(b.length)))
                .then_with(|| by_path(scan.tree.node(a.first()), scan.tree.node(b.first())))
        });

        DuplicateReport {
            min_bytes: self.min_bytes,
            group_count: groups.len(),
            file_count: self.groups.iter().map(|group| group.copies.len()).sum(),
            reclaimable: Reclaimable::total(groups.iter().map(|(_, amount)| *amount)),
            groups: groups
                .into_iter()
                .skip(listed.offset)
                .take(listed.groups)
                .map(|(group, reclaimable)| DuplicateGroup {
                    apparent_bytes: group.length,
                    reclaimable,
                    file_count: group.copies.len(),
                    files: group
                        .copies
                        .iter()
                        .take(listed.files)
                        .map(|copy| kept.describe(scan, copy, listed.files))
                        .collect(),
                })
                .collect(),
            left_out_bytes: self.left_out_bytes,
            unreadable_count: self.unreadable_count,
            changed_count: self.changed_count,
            read_bytes: self.read_bytes,
            elapsed_ms: u64::try_from(self.elapsed.as_millis()).unwrap_or(u64::MAX),
            store_problem: self.store_problem.as_ref().map(ToString::to_string),
        }
    }
}

impl Group {
    fn first(&self) -> NodeId {
        self.copies.first().map_or(NodeId::ROOT, |copy| copy.file)
    }
}

/// The folders of the scan in which everything stays.
struct Kept {
    everything: bool,
    folders: HashSet<NodeId>,
}

impl Kept {
    fn new(scan: &Scan, keep: &[PathBuf]) -> Self {
        let root = scan.tree.root().path();
        let mut folders: HashSet<_> = keep
            .iter()
            .filter_map(|folder| scan.tree.find(folder))
            .map(NodeRef::id)
            .collect();
        // A kept folder can contain a mount represented by a sibling in the tree.
        if scan.tree.is_disk() {
            folders.extend(
                scan.tree
                    .root()
                    .children()
                    .filter(|part| {
                        keep.iter()
                            .any(|folder| Path::new(part.name()).starts_with(folder))
                    })
                    .map(NodeRef::id),
            );
        }
        Self {
            everything: keep.iter().any(|folder| root.starts_with(folder)),
            folders,
        }
    }

    /// Why this copy has to stay, if it does.
    fn protection(&self, scan: &Scan, copy: &OneCopy) -> Option<Protection> {
        let mut names = std::iter::once(&copy.file).chain(&copy.other_names);
        let is_kept = names.any(|&name| {
            let mut around = scan.tree.node(name).ancestors();
            self.everything
                || self.folders.contains(&name)
                || !self.folders.is_empty()
                    && around.any(|folder| self.folders.contains(&folder.id()))
        });
        if is_kept {
            Some(Protection::Kept)
        } else if !scan.tree.node(copy.file).is_owned() {
            Some(Protection::OtherUser)
        } else {
            None
        }
    }

    fn reclaimable(&self, scan: &Scan, group: &Group) -> Reclaimable {
        let copies: Vec<_> = group
            .copies
            .iter()
            .map(|copy| Removal {
                device: scan.tree.device(copy.file),
                blocks: copy.blocks,
                has_names_elsewhere: outside_names(scan, copy) > 0,
                is_protected: self.protection(scan, copy).is_some(),
            })
            .collect();
        savings::reclaimable(&copies)
    }

    fn describe(&self, scan: &Scan, copy: &OneCopy, most_names: usize) -> DuplicateFile {
        let node = scan.tree.node(copy.file);
        DuplicateFile {
            id: node.id(),
            directory: node.parent().map_or(NodeId::ROOT, NodeRef::id),
            path: node.path(),
            allocated_bytes: node.allocated_bytes(),
            modified: node.modified(),
            other_names: copy
                .other_names
                .iter()
                .take(most_names)
                .map(|&name| scan.tree.node(name).path())
                .collect(),
            other_name_count: copy.other_names.len(),
            outside_name_count: outside_names(scan, copy),
            shares_space: matches!(copy.blocks.rest, Rest::Shared(_)),
            protected: self.protection(scan, copy),
        }
    }
}

/// How many names of the file the scan did not find.
pub(super) fn outside_names(scan: &Scan, copy: &OneCopy) -> u64 {
    let known = copy.other_names.len() as u64 + 1;
    let linked = scan.tree.node(copy.file).linked_file();
    linked.map_or(0, |file| file.names.saturating_sub(known))
}
