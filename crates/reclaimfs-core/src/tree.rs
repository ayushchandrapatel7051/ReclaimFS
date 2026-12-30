//! A finished scan in memory: every entry, and the totals of every directory.
//!
//! Entries live in one `Vec` and refer to each other by index. A directory always comes before its
//! contents, so the totals take one loop from the last entry to the first. Nothing here is recursive,
//! and a deep tree cannot overflow the stack.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fmt;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::scan::Entry;

/// Stands for "no entry" in the links between nodes.
const NONE: u32 = u32::MAX;

/// Identifies one entry of one [`ScanTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
pub struct NodeId(u32);

impl NodeId {
    /// The directory that was scanned.
    pub const ROOT: Self = Self(0);

    /// Both ids belong to trees whose combined length was checked by `append_partition`.
    pub(crate) fn shifted(self, base: Self) -> Self {
        Self(self.0 + base.0)
    }

    fn index(self) -> usize {
        self.0 as usize
    }
}

/// What an entry is. Symlinks are never followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// A directory.
    Directory,
    /// A regular file.
    File,
    /// A symbolic link.
    Symlink,
    /// A pipe, socket or device.
    Other,
}

/// Why the scan stopped at an entry. Such an entry is in the tree, but it has no size and no contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Boundary {
    /// Something else is mounted here. This includes bind mounts, whose contents would otherwise be
    /// counted twice.
    MountPoint,
    /// A directory of another filesystem without a mount of its own, such as a Btrfs subvolume.
    OtherFileSystem,
    /// The user excluded it.
    Excluded,
}

/// One entry. The size matters: a scan of a million files keeps a million of them.
#[derive(Debug, Clone, Copy)]
struct Node {
    /// Own size. For directories the whole subtree, once [`TreeBuilder::finish`] has run.
    allocated: u64,
    apparent: u64,
    modified: i64,
    /// Position of the name in [`ScanTree::names`].
    name_start: u32,
    parent: u32,
    /// The first entry in a directory. For a file with several names, its position in
    /// [`ScanTree::linked`]. Nothing for everything else.
    first_child: u32,
    next_sibling: u32,
    /// Files below a directory.
    file_count: u32,
    name_len: u16,
    kind: Kind,
    flags: u8,
}

const _: () = assert!(size_of::<Node>() == 48);

/// The lowest two bits of the flags hold the boundary, zero for none.
const BOUNDARY: u8 = 0b11;
/// The file has more than one hard link.
const HARD_LINKED: u8 = 1 << 2;
/// Another name of the same file carries its size.
const COUNTED_ELSEWHERE: u8 = 1 << 3;
/// The contents of this directory could not be read completely.
const UNREADABLE: u8 = 1 << 4;
/// This directory or one below it is unreadable, so its totals are lower limits.
const INCOMPLETE: u8 = 1 << 5;
/// This entry or one below it belongs to another user.
const FOREIGN: u8 = 1 << 6;
/// This file has several names, or one below this directory has.
const HOLDS_LINKED: u8 = 1 << 7;
/// What a directory takes over from everything in it.
const INHERITED: u8 = INCOMPLETE | FOREIGN | HOLDS_LINKED;

impl Node {
    fn boundary(self) -> Option<Boundary> {
        match self.flags & BOUNDARY {
            1 => Some(Boundary::MountPoint),
            2 => Some(Boundary::OtherFileSystem),
            3 => Some(Boundary::Excluded),
            _ => None,
        }
    }
}

fn boundary_bits(boundary: Option<Boundary>) -> u8 {
    match boundary {
        None => 0,
        Some(Boundary::MountPoint) => 1,
        Some(Boundary::OtherFileSystem) => 2,
        Some(Boundary::Excluded) => 3,
    }
}

/// A file that has several names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkedFile {
    /// Tells this file from every other one with several names in the same scan.
    pub number: u32,
    /// Disk space in use. It is free only when all names are removed.
    pub allocated_bytes: u64,
    /// How long it is.
    pub length_bytes: u64,
    /// How many names the filesystem says it has. Some can be outside the scanned directory.
    pub names: u64,
}

/// What the scan has found so far of a file that has several names.
#[derive(Debug, Default)]
struct Linked {
    /// The names that were found.
    found: Vec<NodeId>,
    /// How many there are.
    names: u64,
}

/// The tree has more entries, or more bytes of names, than its 32-bit indexes can address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TreeFull;

/// Builds a [`ScanTree`] while a scan runs.
pub(crate) struct TreeBuilder {
    root: PathBuf,
    device: u64,
    nodes: Vec<Node>,
    names: Vec<u8>,
    /// Every file that has several names, by device and inode.
    linked: HashMap<(u64, u64), Linked>,
    allocated_so_far: u64,
}

impl TreeBuilder {
    /// Starts a tree with the directory that is scanned.
    pub(crate) fn new(root: PathBuf, entry: &Entry) -> Self {
        Self {
            root,
            device: entry.device,
            nodes: vec![Node {
                allocated: entry.allocated_bytes,
                apparent: entry.apparent_bytes,
                modified: entry.modified,
                name_start: 0,
                parent: NONE,
                first_child: NONE,
                next_sibling: NONE,
                file_count: 0,
                name_len: 0,
                kind: entry.kind,
                flags: if entry.owned { 0 } else { FOREIGN },
            }],
            names: Vec::new(),
            linked: HashMap::new(),
            allocated_so_far: entry.allocated_bytes,
        }
    }

    /// Adds an entry to a directory that is already in the tree. An entry at a boundary keeps its
    /// name, but its size is not counted.
    pub(crate) fn add(
        &mut self,
        parent: NodeId,
        name: &OsStr,
        entry: &Entry,
        boundary: Option<Boundary>,
    ) -> Result<NodeId, TreeFull> {
        let id = u32::try_from(self.nodes.len()).map_err(|_| TreeFull)?;
        if id == NONE {
            return Err(TreeFull);
        }
        let id = NodeId(id);
        let name_start = u32::try_from(self.names.len()).map_err(|_| TreeFull)?;
        let name_len = u16::try_from(name.len()).map_err(|_| TreeFull)?;
        self.names.extend_from_slice(name.as_bytes());

        let mut flags = boundary_bits(boundary);
        if !entry.owned {
            flags |= FOREIGN;
        }
        let (mut allocated, mut apparent) = (entry.allocated_bytes, entry.apparent_bytes);
        if boundary.is_some() {
            (allocated, apparent) = (0, 0);
        } else if entry.kind != Kind::Directory && entry.links > 1 {
            flags |= HARD_LINKED | HOLDS_LINKED;
            let file = self.linked.entry((entry.device, entry.inode)).or_default();
            if file.found.is_empty() {
                self.allocated_so_far = self.allocated_so_far.saturating_add(allocated);
            }
            file.found.push(id);
            // The number can change while the scan runs. Too many names never promise too much.
            file.names = file.names.max(entry.links);
        } else {
            self.allocated_so_far = self.allocated_so_far.saturating_add(allocated);
        }

        let siblings = &mut self.nodes[parent.index()].first_child;
        let next_sibling = std::mem::replace(siblings, id.0);
        self.nodes.push(Node {
            allocated,
            apparent,
            modified: entry.modified,
            name_start,
            parent: parent.0,
            first_child: NONE,
            next_sibling,
            file_count: 0,
            name_len,
            kind: entry.kind,
            flags,
        });
        Ok(id)
    }

    /// Records that the contents of a directory could not be read completely.
    pub(crate) fn mark_unreadable(&mut self, directory: NodeId) {
        self.nodes[directory.index()].flags |= UNREADABLE | INCOMPLETE;
    }

    /// Entries in the tree, including the root.
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Space used by everything added so far, with every hard-linked file counted once.
    pub(crate) fn allocated_so_far(&self) -> u64 {
        self.allocated_so_far
    }

    /// For every path, the deepest directory of the tree on the way to it. That is the path itself if
    /// it leads to such a directory.
    ///
    /// This builds an index of all directories, so look up all paths together.
    pub(crate) fn deepest_directories<'a>(
        &self,
        paths: impl IntoIterator<Item = &'a Path>,
    ) -> Vec<NodeId> {
        let directories: HashMap<_, _> = (1..self.nodes.len())
            .filter_map(|index| u32::try_from(index).ok().map(NodeId))
            .filter(|id| self.nodes[id.index()].kind == Kind::Directory)
            .map(|id| ((self.parent(id), name(&self.nodes, &self.names, id)), id))
            .collect();
        let deepest = |path: &Path| {
            let mut found = NodeId::ROOT;
            for name in path.strip_prefix(&self.root).unwrap_or(Path::new("")) {
                let Some(&child) = directories.get(&(found, name)) else {
                    break;
                };
                found = child;
            }
            found
        };
        paths.into_iter().map(deepest).collect()
    }

    #[cfg(test)]
    fn path(&self, id: NodeId) -> PathBuf {
        path(&self.root, &self.nodes, &self.names, id)
    }

    /// Adds up the totals.
    pub(crate) fn finish(mut self) -> ScanTree {
        let linked = self.count_hard_links_once();

        let mut directory_count = 1;
        for index in (1..self.nodes.len()).rev() {
            let node = self.nodes[index];
            let is_counted = node.boundary().is_none();
            let is_directory = node.kind == Kind::Directory;
            directory_count += u32::from(is_directory && is_counted);

            let parent = &mut self.nodes[node.parent as usize];
            // Sparse files can claim exabytes, so the apparent sizes of a few files can exceed 64 bits.
            parent.allocated = parent.allocated.saturating_add(node.allocated);
            parent.apparent = parent.apparent.saturating_add(node.apparent);
            parent.file_count += if is_directory {
                node.file_count
            } else {
                u32::from(is_counted)
            };
            parent.flags |= node.flags & INHERITED;
        }

        self.nodes.shrink_to_fit();
        self.names.shrink_to_fit();
        ScanTree {
            root: self.root,
            device: self.device,
            partitions: Vec::new(),
            nodes: self.nodes,
            names: self.names,
            linked,
            directory_count,
        }
    }

    /// Leaves the size of a hard-linked file on the first of its names, sorted by path. The order in
    /// which the names were found depends on thread timing. If that decided, two scans of an unchanged
    /// disk would differ.
    ///
    /// Returns the files, and every name knows the position of its file.
    fn count_hard_links_once(&mut self) -> Vec<LinkedFile> {
        let mut files = Vec::with_capacity(self.linked.len());
        for (number, file) in (0..).zip(std::mem::take(&mut self.linked).into_values()) {
            let Linked { found, names } = file;
            let first = found
                .iter()
                .copied()
                .min_by(|&a, &b| self.compare_paths(a, b));
            let first_node = first.map(|id| &self.nodes[id.index()]);
            files.push(LinkedFile {
                number,
                allocated_bytes: first_node.map_or(0, |node| node.allocated),
                length_bytes: first_node.map_or(0, |node| node.apparent),
                names,
            });
            for id in found {
                let node = &mut self.nodes[id.index()];
                node.first_child = number;
                if Some(id) != first {
                    node.allocated = 0;
                    node.apparent = 0;
                    node.flags |= COUNTED_ELSEWHERE;
                }
            }
        }
        files
    }

    /// Orders two entries the way their paths compare. A pnpm store has hundreds of thousands of
    /// hard links, and building all their paths would take longer than adding up the totals.
    ///
    /// Neither entry may be inside the other, which always holds for files.
    fn compare_paths(&self, mut a: NodeId, mut b: NodeId) -> Ordering {
        let (depth_a, depth_b) = (self.depth(a), self.depth(b));
        for _ in depth_b..depth_a {
            a = self.parent(a);
        }
        for _ in depth_a..depth_b {
            b = self.parent(b);
        }
        while self.parent(a) != self.parent(b) {
            a = self.parent(a);
            b = self.parent(b);
        }
        name(&self.nodes, &self.names, a).cmp(name(&self.nodes, &self.names, b))
    }

    fn depth(&self, mut id: NodeId) -> usize {
        let mut depth = 0;
        while id != NodeId::ROOT {
            id = self.parent(id);
            depth += 1;
        }
        depth
    }

    /// The directory that holds an entry. The root is its own parent.
    fn parent(&self, id: NodeId) -> NodeId {
        if id == NodeId::ROOT {
            return id;
        }
        NodeId(self.nodes[id.index()].parent)
    }
}

fn name<'a>(nodes: &[Node], names: &'a [u8], id: NodeId) -> &'a OsStr {
    let node = &nodes[id.index()];
    let start = node.name_start as usize;
    OsStr::from_bytes(&names[start..start + usize::from(node.name_len)])
}

fn path(root: &Path, nodes: &[Node], names: &[u8], id: NodeId) -> PathBuf {
    let mut parts = Vec::new();
    let mut current = id;
    while current != NodeId::ROOT {
        parts.push(name(nodes, names, current));
        current = NodeId(nodes[current.index()].parent);
    }
    let mut path = root.to_path_buf();
    path.extend(parts.into_iter().rev());
    path
}

/// Everything a scan found. It never changes, so any number of threads can read it.
pub struct ScanTree {
    root: PathBuf,
    device: u64,
    /// Each partition occupies a contiguous range, starting at its mount point.
    partitions: Vec<Partition>,
    nodes: Vec<Node>,
    names: Vec<u8>,
    linked: Vec<LinkedFile>,
    directory_count: u32,
}

struct Partition {
    start: NodeId,
    device: u64,
    can_share_blocks: bool,
}

impl ScanTree {
    pub(crate) fn disk(label: PathBuf, complete: bool) -> Self {
        let mut tree = TreeBuilder::new(
            label,
            &Entry {
                kind: Kind::Directory,
                allocated_bytes: 0,
                apparent_bytes: 0,
                modified: 0,
                device: 0,
                inode: 0,
                links: 1,
                owned: false,
            },
        )
        .finish();
        // The heading is not itself a directory on the disk.
        tree.directory_count = 0;
        if !complete {
            tree.nodes[0].flags |= INCOMPLETE;
        }
        tree
    }

    /// Move a measured tree under the disk heading. Absolute mount names reset
    /// the path when it is assembled, even for a partition mounted inside another.
    pub(crate) fn append_partition(
        &mut self,
        mut part: Self,
        can_share_blocks: bool,
    ) -> Result<NodeId, TreeFull> {
        let index = |n| u32::try_from(n).map_err(|_| TreeFull);
        index(self.nodes.len() + part.nodes.len())?;
        index(self.names.len() + part.root.as_os_str().len() + part.names.len())?;
        let base = index(self.nodes.len())?;
        let links = index(self.linked.len())?;
        let mount = index(self.names.len())?;
        let len = u16::try_from(part.root.as_os_str().len()).map_err(|_| TreeFull)?;
        self.names
            .extend_from_slice(part.root.as_os_str().as_bytes());
        let names = index(self.names.len())?;
        self.names.append(&mut part.names);
        for file in &mut part.linked {
            file.number += links;
        }
        self.linked.append(&mut part.linked);
        for node in &mut part.nodes {
            node.name_start += names;
            if node.parent != NONE {
                node.parent += base;
            }
            if node.next_sibling != NONE {
                node.next_sibling += base;
            }
            if node.first_child != NONE {
                node.first_child += if node.flags & HARD_LINKED != 0 {
                    links
                } else {
                    base
                };
            }
        }
        let root = &mut self.nodes[0];
        let child = &mut part.nodes[0];
        child.parent = 0;
        child.name_start = mount;
        child.name_len = len;
        child.next_sibling = std::mem::replace(&mut root.first_child, base);
        root.allocated = root.allocated.saturating_add(child.allocated);
        root.apparent = root.apparent.saturating_add(child.apparent);
        root.flags |= child.flags & INHERITED;
        root.file_count += child.file_count;
        self.directory_count += part.directory_count;
        self.nodes.append(&mut part.nodes);
        let start = NodeId(base);
        self.partitions.push(Partition {
            start,
            device: part.device,
            can_share_blocks,
        });
        Ok(start)
    }

    /// Whether the root is a disk heading instead of a directory on the filesystem.
    #[must_use]
    pub fn is_disk(&self) -> bool {
        !self.partitions.is_empty()
    }

    pub(crate) fn first_directory(&self) -> NodeRef<'_> {
        self.node(
            self.partitions
                .first()
                .map_or(NodeId::ROOT, |part| part.start),
        )
    }

    fn partition(&self, id: NodeId) -> Option<&Partition> {
        let end = self.partitions.partition_point(|part| part.start <= id);
        self.partitions[..end].last()
    }

    pub(crate) fn device(&self, id: NodeId) -> u64 {
        self.partition(id).map_or(self.device, |part| part.device)
    }

    pub(crate) fn sharing(&self, id: NodeId) -> Option<bool> {
        self.partition(id).map(|part| part.can_share_blocks)
    }

    pub(crate) fn may_share(&self) -> bool {
        self.partitions.iter().any(|part| part.can_share_blocks)
    }

    /// The directory that was scanned.
    #[must_use]
    pub fn root(&self) -> NodeRef<'_> {
        self.node(NodeId::ROOT)
    }

    /// Looks up an entry.
    ///
    /// # Panics
    ///
    /// Panics if the id belongs to another, larger tree.
    #[must_use]
    pub fn node(&self, id: NodeId) -> NodeRef<'_> {
        assert!(id.index() < self.nodes.len(), "the id is from another tree");
        NodeRef { tree: self, id }
    }

    /// Looks up an entry by an id that may come from elsewhere, such as the user interface.
    #[must_use]
    pub fn get(&self, id: NodeId) -> Option<NodeRef<'_>> {
        (id.index() < self.nodes.len()).then_some(NodeRef { tree: self, id })
    }

    /// Every entry, directories before their contents. The order is otherwise arbitrary and can
    /// differ between two scans of the same directory.
    pub fn nodes(&self) -> impl Iterator<Item = NodeRef<'_>> {
        (0..self.nodes.len())
            .filter_map(|index| u32::try_from(index).ok())
            .map(|index| NodeRef {
                tree: self,
                id: NodeId(index),
            })
    }

    /// The entry at an absolute path. `None` if the scan did not come across it.
    ///
    /// This is for paths that the system or the settings name. A path that was shown to the user can
    /// have lost bytes and must not come back here.
    #[must_use]
    pub fn find(&self, path: &Path) -> Option<NodeRef<'_>> {
        let root = if self.is_disk() {
            self.root()
                .children()
                .filter(|node| path.starts_with(node.name()))
                .max_by_key(|node| node.name().len())?
        } else {
            self.root()
        };
        path.strip_prefix(root.name())
            .ok()?
            .iter()
            .try_fold(root, NodeRef::child)
    }

    /// Directories that were counted, including the scanned one.
    #[must_use]
    pub fn directory_count(&self) -> u32 {
        self.directory_count
    }
}

/// Prints a summary. The derived output would have a line for every file.
impl fmt::Debug for ScanTree {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ScanTree")
            .field("root", &self.root)
            .field("entries", &self.nodes.len())
            .finish_non_exhaustive()
    }
}

/// One entry of a [`ScanTree`].
#[derive(Debug, Clone, Copy)]
pub struct NodeRef<'a> {
    tree: &'a ScanTree,
    id: NodeId,
}

impl<'a> NodeRef<'a> {
    pub(crate) fn is_disk_heading(self) -> bool {
        self.id == NodeId::ROOT && self.tree.is_disk()
    }

    fn data(self) -> &'a Node {
        &self.tree.nodes[self.id.index()]
    }

    /// Identifies this entry in its tree.
    #[must_use]
    pub fn id(self) -> NodeId {
        self.id
    }

    /// The name of the entry. For the scanned directory this is its whole path.
    #[must_use]
    pub fn name(self) -> &'a OsStr {
        if self.id == NodeId::ROOT {
            return self.tree.root.as_os_str();
        }
        name(&self.tree.nodes, &self.tree.names, self.id)
    }

    /// The absolute path of the entry.
    #[must_use]
    pub fn path(self) -> PathBuf {
        path(&self.tree.root, &self.tree.nodes, &self.tree.names, self.id)
    }

    /// What the entry is.
    #[must_use]
    pub fn kind(self) -> Kind {
        self.data().kind
    }

    /// Disk space in use, for a directory including everything below it. Zero if another name of the
    /// same file carries the size, see [`Self::is_counted_elsewhere`].
    #[must_use]
    pub fn allocated_bytes(self) -> u64 {
        self.data().allocated
    }

    /// Length of a file or symlink, for a directory the sum of everything below it.
    #[must_use]
    pub fn apparent_bytes(self) -> u64 {
        self.data().apparent
    }

    /// When the content last changed, in Unix seconds. For a directory this is when a name in it was
    /// last added or removed.
    #[must_use]
    pub fn modified(self) -> i64 {
        self.data().modified
    }

    /// Files below a directory, not counting directories. Every name of a hard-linked file counts.
    #[must_use]
    pub fn file_count(self) -> u32 {
        self.data().file_count
    }

    /// Why the scan stopped here, if it did.
    #[must_use]
    pub fn boundary(self) -> Option<Boundary> {
        self.data().boundary()
    }

    /// Whether the file has more than one hard link.
    #[must_use]
    pub fn is_hard_linked(self) -> bool {
        self.data().flags & HARD_LINKED != 0
    }

    /// Whether another name of the same file carries its size.
    #[must_use]
    pub fn is_counted_elsewhere(self) -> bool {
        self.data().flags & COUNTED_ELSEWHERE != 0
    }

    /// The file behind this name, if it has more than one.
    #[must_use]
    pub fn linked_file(self) -> Option<LinkedFile> {
        let node = self.data();
        self.is_hard_linked()
            .then(|| self.tree.linked[node.first_child as usize])
    }

    /// Whether this file has more than one hard link, or any file below this directory has.
    #[must_use]
    pub fn holds_hard_links(self) -> bool {
        self.data().flags & HOLDS_LINKED != 0
    }

    /// Whether this entry and everything below it belongs to the user who ran the scan.
    #[must_use]
    pub fn is_owned(self) -> bool {
        self.data().flags & FOREIGN == 0
    }

    /// Whether the contents of this directory could not be read completely.
    #[must_use]
    pub fn is_unreadable(self) -> bool {
        self.data().flags & UNREADABLE != 0
    }

    /// Whether everything below could be read. If not, the sizes are lower limits.
    #[must_use]
    pub fn is_complete(self) -> bool {
        self.data().flags & INCOMPLETE == 0
    }

    /// The directory that holds this entry. `None` for the scanned directory.
    #[must_use]
    pub fn parent(self) -> Option<Self> {
        (self.id != NodeId::ROOT).then(|| Self {
            tree: self.tree,
            id: NodeId(self.data().parent),
        })
    }

    /// The directories around this entry, from the one that holds it to the scanned one.
    pub fn ancestors(self) -> impl Iterator<Item = NodeRef<'a>> {
        std::iter::successors(self.parent(), |node| node.parent())
    }

    /// Everything below this directory. See [`Descendants`].
    #[must_use]
    pub fn descendants(self) -> Descendants<'a> {
        Descendants {
            top: self,
            last: Some(self),
            skip: false,
        }
    }

    /// The entry with this name directly in this directory.
    #[must_use]
    pub fn child(self, name: &OsStr) -> Option<NodeRef<'a>> {
        self.children().find(|child| child.name() == name)
    }

    /// The entries of a directory, in no particular order.
    pub fn children(self) -> impl Iterator<Item = NodeRef<'a>> {
        // For a file with several names, this field has another meaning.
        let first = match self.kind() {
            Kind::Directory => self.link(self.data().first_child),
            Kind::File | Kind::Symlink | Kind::Other => None,
        };
        std::iter::successors(first, |child| child.next_sibling())
    }

    fn next_sibling(self) -> Option<Self> {
        self.link(self.data().next_sibling)
    }

    /// The entry that a link between nodes leads to.
    fn link(self, index: u32) -> Option<Self> {
        (index != NONE).then_some(Self {
            tree: self.tree,
            id: NodeId(index),
        })
    }

    /// The `count` entries of a directory that use the most disk space, largest first. Entries of the
    /// same size are sorted by name.
    #[must_use]
    pub fn largest_children(self, count: usize) -> Vec<NodeRef<'a>> {
        let mut children: Vec<_> = self.children().collect();
        children.sort_unstable_by(|a, b| {
            b.allocated_bytes()
                .cmp(&a.allocated_bytes())
                .then_with(|| a.name().cmp(b.name()))
        });
        children.truncate(count);
        children
    }
}

/// Goes through everything below a directory. A directory comes before its contents.
#[derive(Debug, Clone)]
pub struct Descendants<'a> {
    top: NodeRef<'a>,
    /// What was returned last. At the start the directory itself, at the end nothing.
    last: Option<NodeRef<'a>>,
    /// Whether to leave out the contents of `last`.
    skip: bool,
}

impl Descendants<'_> {
    /// Leaves out the contents of the entry that was returned last.
    pub fn skip_contents(&mut self) {
        self.skip = true;
    }
}

impl<'a> Iterator for Descendants<'a> {
    type Item = NodeRef<'a>;

    fn next(&mut self) -> Option<NodeRef<'a>> {
        let mut at = self.last?;
        let skip = std::mem::take(&mut self.skip);
        let mut next = if skip { None } else { at.children().next() };
        // Without contents it goes on next to the entry, or next to a directory around it.
        while next.is_none() && at.id != self.top.id {
            next = at.next_sibling();
            if next.is_none() {
                at = at.parent()?;
            }
        }
        self.last = next;
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: Kind, allocated: u64, apparent: u64) -> Entry {
        Entry {
            kind,
            allocated_bytes: allocated,
            apparent_bytes: apparent,
            modified: 0,
            device: 1,
            inode: 0,
            links: 1,
            owned: true,
        }
    }

    /// A tree rooted at `/data`, whose own blocks are 4096 bytes.
    fn builder() -> TreeBuilder {
        TreeBuilder::new("/data".into(), &entry(Kind::Directory, 4096, 0))
    }

    fn add(builder: &mut TreeBuilder, parent: NodeId, name: &str, entry: &Entry) -> NodeId {
        builder.add(parent, OsStr::new(name), entry, None).unwrap()
    }

    fn directory(builder: &mut TreeBuilder, parent: NodeId, name: &str) -> NodeId {
        add(builder, parent, name, &entry(Kind::Directory, 4096, 0))
    }

    fn file(builder: &mut TreeBuilder, parent: NodeId, name: &str, bytes: u64) -> NodeId {
        add(builder, parent, name, &entry(Kind::File, bytes, bytes))
    }

    /// One name of a file of 8192 allocated and 5000 apparent bytes with three links.
    fn link(inode: u64) -> Entry {
        Entry {
            inode,
            links: 3,
            ..entry(Kind::File, 8192, 5000)
        }
    }

    fn names<'a>(nodes: impl IntoIterator<Item = NodeRef<'a>>) -> Vec<&'a str> {
        nodes
            .into_iter()
            .map(|node| node.name().to_str().unwrap())
            .collect()
    }

    fn sizes(tree: &ScanTree, id: NodeId) -> (u64, u64, u32) {
        let node = tree.node(id);
        (
            node.allocated_bytes(),
            node.apparent_bytes(),
            node.file_count(),
        )
    }

    #[test]
    fn everything_below_a_directory_comes_after_the_directory_that_holds_it() {
        let mut builder = builder();
        let web = directory(&mut builder, NodeId::ROOT, "web-app");
        let packages = directory(&mut builder, web, "packages");
        file(&mut builder, packages, "a", 1);
        file(&mut builder, packages, "b", 1);
        directory(&mut builder, web, "empty");
        file(&mut builder, web, "notes", 1);
        directory(&mut builder, NodeId::ROOT, "ml-lab");
        let tree = builder.finish();

        let below = |id| names(tree.node(id).descendants());
        assert_eq!(below(web), ["notes", "empty", "packages", "b", "a"]);
        assert_eq!(below(packages), ["b", "a"]);
        assert_eq!(below(NodeId::ROOT).len(), 7);
        let empty = tree.find(Path::new("/data/web-app/empty")).unwrap();
        assert_eq!(empty.descendants().count(), 0);

        // Without the contents of one directory.
        let mut walk = tree.root().descendants();
        let mut seen = Vec::new();
        while let Some(node) = walk.next() {
            seen.push(node.name().to_str().unwrap());
            if node.id() == packages {
                walk.skip_contents();
            }
        }
        assert_eq!(seen, ["ml-lab", "web-app", "notes", "empty", "packages"]);
        assert!(walk.next().is_none(), "it started again");
    }

    #[test]
    fn an_entry_is_found_by_its_path_and_knows_what_is_around_it() {
        let mut builder = builder();
        let web = directory(&mut builder, NodeId::ROOT, "web-app");
        let notes = file(&mut builder, web, "notes", 1);
        let tree = builder.finish();

        let find = |path: &str| tree.find(Path::new(path)).map(NodeRef::id);
        assert_eq!(find("/data"), Some(NodeId::ROOT));
        assert_eq!(find("/data/web-app/notes"), Some(notes));
        for missing in [
            "/data/notes",
            "/data/web-app/notes/deeper",
            "/",
            "/other",
            "/database",
        ] {
            assert_eq!(find(missing), None, "{missing}");
        }
        let around: Vec<_> = tree.node(notes).ancestors().map(NodeRef::id).collect();
        assert_eq!(around, [web, NodeId::ROOT]);
        assert_eq!(tree.root().ancestors().count(), 0);
        let child = tree.root().child(OsStr::new("web-app")).map(NodeRef::id);
        assert_eq!(child, Some(web));
    }

    #[test]
    fn a_file_with_several_names_is_the_same_file_behind_each() {
        let mut builder = builder();
        let web = directory(&mut builder, NodeId::ROOT, "web-app");
        let ml = directory(&mut builder, NodeId::ROOT, "ml-lab");
        let first = add(&mut builder, web, "a", &link(7));
        let second = add(&mut builder, ml, "b", &link(7));
        let other = add(&mut builder, ml, "c", &link(8));
        let plain = file(&mut builder, ml, "d", 1);
        let tree = builder.finish();

        let file = |id| tree.node(id).linked_file();
        assert_eq!(file(first), file(second));
        let found = file(first).unwrap();
        assert_eq!((found.allocated_bytes, found.names), (8192, 3));
        assert_ne!(file(other).unwrap().number, found.number);
        assert_eq!(file(other).unwrap().allocated_bytes, 8192);
        assert_eq!(file(plain), None);
        assert_eq!(tree.node(first).children().count(), 0);
        assert_eq!(tree.node(first).descendants().count(), 0);

        assert!(tree.node(web).holds_hard_links() && tree.root().holds_hard_links());
        assert!(!tree.node(plain).holds_hard_links());
    }

    #[test]
    fn something_of_another_user_counts_for_every_directory_around_it() {
        let mut builder = builder();
        let web = directory(&mut builder, NodeId::ROOT, "web-app");
        let ml = directory(&mut builder, NodeId::ROOT, "ml-lab");
        let foreign = Entry {
            owned: false,
            ..entry(Kind::File, 1, 1)
        };
        let theirs = add(&mut builder, ml, "root-file", &foreign);
        let own = file(&mut builder, ml, "own-file", 1);
        let tree = builder.finish();
        let owned = |id| tree.node(id).is_owned();
        assert!(owned(web) && owned(own));
        assert!(!owned(theirs) && !owned(ml) && !owned(NodeId::ROOT));

        let root = Entry {
            owned: false,
            ..entry(Kind::Directory, 0, 0)
        };
        assert!(
            !TreeBuilder::new("/data".into(), &root)
                .finish()
                .root()
                .is_owned()
        );
    }

    #[test]
    fn a_path_leads_to_the_deepest_directory_on_the_way() {
        let mut builder = builder();
        let web = directory(&mut builder, NodeId::ROOT, "web-app");
        let ml = directory(&mut builder, NodeId::ROOT, "ml-lab");
        let web_cache = directory(&mut builder, web, "cache");
        let ml_cache = directory(&mut builder, ml, "cache");
        file(&mut builder, ml, "weights", 1);

        let cases = [
            ("/data", NodeId::ROOT),
            ("/data/ml-lab", ml),
            ("/data/web-app/cache", web_cache),
            ("/data/ml-lab/cache", ml_cache),
            // Names that are missing from the tree, or are no directory.
            ("/data/ml-lab/cache/lost/deeper", ml_cache),
            ("/data/ml-lab/weights", ml),
            ("/data/cache", NodeId::ROOT),
            ("/other/ml-lab", NodeId::ROOT),
        ];
        let found = builder.deepest_directories(cases.map(|(path, _)| Path::new(path)));
        assert_eq!(found, cases.map(|(_, expected)| expected));
    }

    #[test]
    fn totals_include_every_level_and_the_directories_themselves() {
        let mut builder = builder();
        let web = directory(&mut builder, NodeId::ROOT, "web-app");
        let source = directory(&mut builder, web, "src");
        file(&mut builder, source, "main.rs", 100);
        file(&mut builder, source, "lib.rs", 20);
        file(&mut builder, web, "README.md", 3);
        let empty = directory(&mut builder, NodeId::ROOT, "ml-lab");
        add(
            &mut builder,
            NodeId::ROOT,
            "latest",
            &entry(Kind::Symlink, 0, 7),
        );
        add(
            &mut builder,
            NodeId::ROOT,
            "pipe",
            &entry(Kind::Other, 0, 0),
        );
        assert_eq!(builder.len(), 9);
        let tree = builder.finish();

        assert_eq!(sizes(&tree, source), (4096 + 120, 120, 2));
        assert_eq!(sizes(&tree, web), (2 * 4096 + 123, 123, 3));
        assert_eq!(sizes(&tree, empty), (4096, 0, 0));
        assert_eq!(sizes(&tree, NodeId::ROOT), (4 * 4096 + 123, 130, 5));
        assert_eq!(tree.directory_count(), 4);
        assert!(tree.root().is_complete());
    }

    #[test]
    fn the_first_path_carries_the_size_of_a_hard_linked_file() {
        // Component by component `a/x` sorts before `a-b`. Byte by byte it would be the other way.
        for reversed in [false, true] {
            let mut builder = builder();
            let a = directory(&mut builder, NodeId::ROOT, "a");
            let mut places = [(a, "x"), (NodeId::ROOT, "a-b"), (NodeId::ROOT, "z")];
            if reversed {
                places.reverse();
            }
            let ids = places.map(|(parent, name)| add(&mut builder, parent, name, &link(7)));
            let so_far = builder.allocated_so_far();
            let tree = builder.finish();

            for id in ids {
                let node = tree.node(id);
                let first = node.path() == Path::new("/data/a/x");
                assert!(node.is_hard_linked());
                assert_eq!(node.is_counted_elsewhere(), !first, "{:?}", node.path());
                assert_eq!(node.allocated_bytes(), if first { 8192 } else { 0 });
                assert_eq!(node.apparent_bytes(), if first { 5000 } else { 0 });
            }
            assert_eq!(sizes(&tree, a), (4096 + 8192, 5000, 1));
            assert_eq!(sizes(&tree, NodeId::ROOT), (2 * 4096 + 8192, 5000, 3));
            assert_eq!(so_far, tree.root().allocated_bytes());
        }
    }

    #[test]
    fn files_compare_like_their_paths() {
        let mut builder = builder();
        let mut directories = vec![NodeId::ROOT];
        for (parent, name) in [(0, "a"), (0, "a-b"), (1, "b"), (3, "a"), (2, "b"), (0, "z")] {
            directories.push(directory(&mut builder, directories[parent], name));
        }
        let mut files = Vec::new();
        for directory in directories {
            for name in ["0", "aa", "zz"] {
                files.push(file(&mut builder, directory, name, 1));
            }
        }
        for &a in &files {
            for &b in &files {
                assert_eq!(
                    builder.compare_paths(a, b),
                    builder.path(a).cmp(&builder.path(b)),
                    "{:?} and {:?}",
                    builder.path(a),
                    builder.path(b),
                );
            }
        }
    }

    #[test]
    fn a_hard_linked_file_with_one_name_inside_keeps_its_size() {
        let mut builder = builder();
        let only = add(&mut builder, NodeId::ROOT, "only", &link(7));
        let tree = builder.finish();

        let node = tree.node(only);
        assert!(node.is_hard_linked());
        assert!(!node.is_counted_elsewhere());
        assert_eq!(sizes(&tree, NodeId::ROOT), (4096 + 8192, 5000, 1));
    }

    #[test]
    fn the_same_inode_on_another_device_is_another_file() {
        let mut builder = builder();
        add(&mut builder, NodeId::ROOT, "a", &link(7));
        add(
            &mut builder,
            NodeId::ROOT,
            "b",
            &Entry {
                device: 2,
                ..link(7)
            },
        );
        assert_eq!(builder.allocated_so_far(), 4096 + 2 * 8192);
        let tree = builder.finish();

        assert!(tree.nodes().all(|node| !node.is_counted_elsewhere()));
        assert_eq!(sizes(&tree, NodeId::ROOT), (4096 + 2 * 8192, 10000, 2));
    }

    #[test]
    fn an_entry_at_a_boundary_has_a_name_and_nothing_else() {
        let boundaries = [
            Boundary::MountPoint,
            Boundary::OtherFileSystem,
            Boundary::Excluded,
        ];
        for boundary in boundaries {
            let mut builder = builder();
            let entries = [
                ("directory", entry(Kind::Directory, 4096, 0)),
                ("file", entry(Kind::File, 100, 100)),
                ("linked", link(7)),
            ];
            let ids = entries.map(|(name, entry)| {
                builder
                    .add(NodeId::ROOT, OsStr::new(name), &entry, Some(boundary))
                    .unwrap()
            });
            assert_eq!(builder.allocated_so_far(), 4096);
            let tree = builder.finish();

            for id in ids {
                let node = tree.node(id);
                assert_eq!(node.boundary(), Some(boundary));
                assert_eq!(sizes(&tree, id), (0, 0, 0));
                assert!(!node.is_hard_linked());
            }
            assert_eq!(sizes(&tree, NodeId::ROOT), (4096, 0, 0));
            assert_eq!(tree.directory_count(), 1);
            assert_eq!(tree.root().boundary(), None);
        }
    }

    #[test]
    fn every_directory_above_an_unreadable_one_is_incomplete() {
        let mut builder = builder();
        let web = directory(&mut builder, NodeId::ROOT, "web-app");
        let locked = directory(&mut builder, web, "locked");
        let open = directory(&mut builder, web, "open");
        let other = directory(&mut builder, NodeId::ROOT, "ml-lab");
        builder.mark_unreadable(locked);
        let tree = builder.finish();

        for id in [NodeId::ROOT, web, locked] {
            assert!(!tree.node(id).is_complete(), "{id:?}");
        }
        for id in [open, other] {
            assert!(tree.node(id).is_complete(), "{id:?}");
        }
        assert!(tree.node(locked).is_unreadable());
        assert!(!tree.node(web).is_unreadable());
        assert_eq!(sizes(&tree, locked), (4096, 0, 0));
    }

    #[test]
    fn names_keep_their_bytes_and_paths_start_at_the_root() {
        let mut builder = builder();
        let odd = OsStr::from_bytes(b"caf\xe9\nbar");
        let parent = builder
            .add(NodeId::ROOT, odd, &entry(Kind::Directory, 0, 0), None)
            .unwrap();
        let middle = directory(&mut builder, parent, "src");
        let deep = file(&mut builder, middle, "main.rs", 1);
        let expected = Path::new("/data").join(odd);
        assert_eq!(builder.path(deep), expected.join("src/main.rs"));
        let tree = builder.finish();

        assert_eq!(tree.root().name(), "/data");
        assert_eq!(tree.root().path(), Path::new("/data"));
        assert_eq!(tree.node(parent).name(), odd);
        assert_eq!(tree.node(parent).path(), expected);
        assert_eq!(tree.node(deep).name(), "main.rs");
        assert_eq!(tree.node(deep).path(), expected.join("src/main.rs"));
    }

    #[test]
    fn the_largest_children_come_first_and_ties_are_sorted_by_name() {
        let mut builder = builder();
        file(&mut builder, NodeId::ROOT, "small", 1);
        file(&mut builder, NodeId::ROOT, "tie-b", 500);
        let large = directory(&mut builder, NodeId::ROOT, "large");
        file(&mut builder, large, "inside", 1000);
        file(&mut builder, NodeId::ROOT, "tie-a", 500);
        let tree = builder.finish();
        let root = tree.root();

        let mut children = names(root.children());
        children.sort_unstable();
        assert_eq!(children, ["large", "small", "tie-a", "tie-b"]);

        let all = ["large", "tie-a", "tie-b", "small"];
        assert_eq!(names(root.largest_children(4)), all);
        assert_eq!(names(root.largest_children(usize::MAX)), all);
        assert_eq!(names(root.largest_children(2)), ["large", "tie-a"]);
        assert!(root.largest_children(0).is_empty());
    }

    #[test]
    fn nodes_lists_directories_before_their_contents() {
        let mut builder = builder();
        let a = directory(&mut builder, NodeId::ROOT, "a");
        let b = directory(&mut builder, NodeId::ROOT, "b");
        let inner = directory(&mut builder, b, "inner");
        file(&mut builder, a, "one", 1);
        file(&mut builder, inner, "two", 2);
        let tree = builder.finish();

        let mut seen = Vec::new();
        for node in tree.nodes() {
            for child in node.children() {
                assert!(!seen.contains(&child.id()));
            }
            seen.push(node.id());
        }
        assert_eq!(seen.len(), 6);
        assert_eq!(seen[0], NodeId::ROOT);
    }

    #[test]
    fn a_very_deep_tree_does_not_overflow_the_stack() {
        const DEPTH: u32 = 10_000;
        let work = || {
            let mut builder = builder();
            let mut deepest = NodeId::ROOT;
            for _ in 0..DEPTH {
                deepest = directory(&mut builder, deepest, "d");
            }
            // Two names of one file, so that their paths are compared.
            add(&mut builder, deepest, "b", &link(7));
            let first = add(&mut builder, deepest, "a", &link(7));
            builder.mark_unreadable(deepest);
            let tree = builder.finish();

            assert_eq!(tree.directory_count(), DEPTH + 1);
            let total = u64::from(DEPTH + 1) * 4096 + 8192;
            assert_eq!(sizes(&tree, NodeId::ROOT), (total, 5000, 2));
            assert!(!tree.root().is_complete());
            assert!(!tree.node(first).is_counted_elsewhere());
            let path = tree.node(first).path();
            assert_eq!(path.components().count(), DEPTH as usize + 3);
        };
        std::thread::Builder::new()
            .stack_size(128 * 1024)
            .spawn(work)
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn totals_stop_at_the_largest_number() {
        let mut builder = builder();
        let huge = directory(&mut builder, NodeId::ROOT, "huge");
        file(&mut builder, huge, "a", u64::MAX - 1);
        file(&mut builder, huge, "b", u64::MAX - 1);
        assert_eq!(builder.allocated_so_far(), u64::MAX);
        let tree = builder.finish();

        assert_eq!(sizes(&tree, huge), (u64::MAX, u64::MAX, 2));
        assert_eq!(sizes(&tree, NodeId::ROOT), (u64::MAX, u64::MAX, 2));
    }
}
