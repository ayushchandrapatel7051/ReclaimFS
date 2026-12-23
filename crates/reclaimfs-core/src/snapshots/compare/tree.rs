//! The entries of two snapshots as one tree, and how much each of them changed.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use crate::snapshots::{DIRECTORY_BYTES, Details, FILE_BYTES};
use crate::store::Stored;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::snapshots) enum When {
    Before,
    After,
}

impl When {
    fn other(self) -> Self {
        match self {
            Self::Before => Self::After,
            Self::After => Self::Before,
        }
    }
}

/// An entry as one snapshot has it.
type Side = Option<(u64, Details)>;

/// A directory or file that at least one of the two snapshots has.
struct Node {
    parent: Option<usize>,
    name: OsString,
    is_directory: bool,
    /// Before and after.
    sides: [Side; 2],
    /// Whether the side that is missing is known to have had nothing: something else was at the path.
    absent_is_empty: bool,
}

/// Both snapshots. A directory comes before what is in it, and the scanned one first.
pub(in crate::snapshots) struct Tree {
    nodes: Vec<Node>,
    /// Files with another path than before: where each one was and where it is.
    pub(super) moves: Vec<(usize, usize)>,
}

/// How much each entry has grown and shrunk, with what is in it.
pub(super) struct Changes {
    pub(super) grown: Vec<u64>,
    pub(super) shrunk: Vec<u64>,
}

impl Tree {
    pub(super) fn new(before: Vec<Stored>, after: Vec<Stored>) -> Self {
        let mut tree = Self {
            nodes: merge(before, after),
            moves: Vec::new(),
        };
        tree.find_moves();
        tree
    }

    pub(in crate::snapshots) fn len(&self) -> usize {
        self.nodes.len()
    }

    pub(in crate::snapshots) fn parent(&self, at: usize) -> Option<usize> {
        self.nodes[at].parent
    }

    /// Of the scanned directory the whole path.
    pub(in crate::snapshots) fn name(&self, at: usize) -> &OsStr {
        &self.nodes[at].name
    }

    pub(super) fn is_directory(&self, at: usize) -> bool {
        self.nodes[at].is_directory
    }

    pub(in crate::snapshots) fn path(&self, at: usize) -> PathBuf {
        let mut names = vec![self.name(at)];
        let mut at = at;
        while let Some(parent) = self.parent(at) {
            names.push(self.name(parent));
            at = parent;
        }
        names.into_iter().rev().collect()
    }

    /// The size that a snapshot holds.
    pub(in crate::snapshots) fn recorded(&self, at: usize, when: When) -> Option<u64> {
        self.nodes[at].sides[when as usize].map(|(bytes, _)| bytes)
    }

    /// The inode number of a file.
    pub(in crate::snapshots) fn inode(&self, at: usize, when: When) -> Option<u64> {
        match self.nodes[at].sides[when as usize] {
            Some((_, Details::File { inode, .. })) if inode != 0 => Some(inode),
            _ => None,
        }
    }

    /// Whether it is known that there was nothing at the path on the side that has no record.
    pub(in crate::snapshots) fn absent_is_empty(&self, at: usize) -> bool {
        self.nodes[at].absent_is_empty
    }

    /// Whether the file is the new place of a moved one.
    pub(in crate::snapshots) fn moved_here(&self) -> Vec<bool> {
        let mut moved = vec![false; self.len()];
        for &(_, to) in &self.moves {
            moved[to] = true;
        }
        moved
    }

    /// The files that one side has and the other has not, without those that were moved: where each
    /// one is, its size and when it changed.
    pub(super) fn files_only_in(&self, when: When) -> impl Iterator<Item = (usize, u64, i64)> {
        let mut moved = vec![false; self.len()];
        for &(from, to) in &self.moves {
            moved[from] = true;
            moved[to] = true;
        }
        self.nodes.iter().enumerate().filter_map(move |(at, node)| {
            match (node.sides[when as usize], node.sides[when.other() as usize]) {
                (Some((bytes, Details::File { modified, .. })), None) if !moved[at] => {
                    Some((at, bytes, modified))
                }
                _ => None,
            }
        })
    }

    /// Whether everything in it could be read both times. Where one side has no record, the nearest
    /// directory around it that has one tells.
    pub(super) fn is_exact(&self, at: usize) -> bool {
        [When::Before, When::After].into_iter().all(|when| {
            let mut at = Some(at);
            while let Some(entry) = at {
                if let Some((_, Details::Directory { complete, .. })) =
                    self.nodes[entry].sides[when as usize]
                {
                    return complete;
                }
                at = self.parent(entry);
            }
            true
        })
    }

    /// A file that has left its path and one that has arrived at another one are the same if inode,
    /// size and time of the last change agree. A path with two different files becomes two entries if
    /// one of them was moved.
    fn find_moves(&mut self) {
        type Identity = (u64, u64, i64);
        let identity = |side: Side| match side {
            Some((bytes, Details::File { modified, inode })) if inode != 0 => {
                Some((inode, bytes, modified))
            }
            _ => None,
        };
        let mut found: HashMap<Identity, [Vec<usize>; 2]> = HashMap::new();
        for (at, node) in self.nodes.iter().enumerate() {
            for when in [When::Before, When::After] {
                let Some(file) = identity(node.sides[when as usize]) else {
                    continue;
                };
                let here = self.inode(at, when.other());
                if here != Some(file.0) {
                    found.entry(file).or_default()[when as usize].push(at);
                }
            }
        }

        let mut pairs = Vec::new();
        for [mut left, mut arrived] in found.into_values() {
            if left.is_empty() || arrived.is_empty() {
                continue;
            }
            // Several candidates are possible only in odd cases. The same name is the best guess, and
            // else the order of the paths, so that the result is the same every time.
            left.sort_by_cached_key(|&at| self.path(at));
            arrived.sort_by_cached_key(|&at| self.path(at));
            left.retain(|&from| {
                let same_name = arrived
                    .iter()
                    .position(|&to| self.name(to) == self.name(from));
                if let Some(position) = same_name {
                    pairs.push((from, arrived.remove(position)));
                }
                same_name.is_none()
            });
            pairs.extend(left.into_iter().zip(arrived));
        }
        pairs.sort_unstable();

        // Where a file has left a path that has another one now, the old one gets an entry of its own.
        for (from, _) in &mut pairs {
            let node = &mut self.nodes[*from];
            if node.sides[When::After as usize].is_none() {
                continue;
            }
            let old = Node {
                parent: node.parent,
                name: node.name.clone(),
                is_directory: false,
                sides: [node.sides[When::Before as usize].take(), None],
                absent_is_empty: true,
            };
            node.absent_is_empty = true;
            *from = self.nodes.len();
            self.nodes.push(old);
        }
        // The same where a moved file has replaced another one.
        for &(_, to) in &pairs {
            let node = &mut self.nodes[to];
            let Some(replaced) = node.sides[When::Before as usize].take() else {
                continue;
            };
            node.absent_is_empty = true;
            let old = Node {
                parent: node.parent,
                name: node.name.clone(),
                is_directory: false,
                sides: [Some(replaced), None],
                absent_is_empty: true,
            };
            self.nodes.push(old);
        }
        self.moves = pairs;
    }

    /// Moved files count nowhere: they take no more space than before, so they explain nothing.
    pub(super) fn changes(&self) -> Changes {
        let sizes = self.sizes();
        let mut own: Vec<i64> = sizes
            .iter()
            .map(|[before, after]| after.cast_signed() - before.cast_signed())
            .collect();
        for (at, [before, after]) in sizes.iter().enumerate() {
            if let Some(parent) = self.parent(at) {
                own[parent] -= after.cast_signed() - before.cast_signed();
            }
        }
        let mut grown: Vec<u64> = own.iter().map(|&own| own.max(0).unsigned_abs()).collect();
        let mut shrunk: Vec<u64> = own.iter().map(|&own| own.min(0).unsigned_abs()).collect();
        for at in (0..self.len()).rev() {
            if let Some(parent) = self.parent(at) {
                grown[parent] += grown[at];
                shrunk[parent] += shrunk[at];
            }
        }
        Changes { grown, shrunk }
    }

    /// The size of every entry before and after, without the moved files, and with a size for each
    /// side that has no record.
    ///
    /// From the top down, the unknown sizes in a directory are chosen so that the part of it that no
    /// entry stands for changes as little as possible, without any entry changing more than it must.
    fn sizes(&self) -> Vec<[u64; 2]> {
        // What moved files take of each entry, which is left out.
        let mut moved = vec![[0_u64; 2]; self.len()];
        for &(from, to) in &self.moves {
            let bytes = self.recorded(to, When::After).unwrap_or_default();
            moved[from][When::Before as usize] += bytes;
            moved[to][When::After as usize] += bytes;
        }
        let mut children = vec![Vec::new(); self.len()];
        for at in (0..self.len()).rev() {
            if let Some(parent) = self.parent(at) {
                for side in 0..2 {
                    moved[parent][side] += moved[at][side];
                }
                children[parent].push(at);
            }
        }

        let mut sizes: Vec<[u64; 2]> = self
            .nodes
            .iter()
            .zip(&moved)
            .map(|(node, moved)| {
                [0, 1].map(|side| {
                    node.sides[side].map_or(0, |(bytes, _)| bytes.saturating_sub(moved[side]))
                })
            })
            .collect();
        for (at, mut inside) in children.into_iter().enumerate() {
            inside.sort_by(|&a, &b| self.name(a).cmp(self.name(b)));
            // What the directory holds beyond its recorded entries, on each side.
            let spare = [0, 1].map(|side| {
                let known: u64 = inside.iter().map(|&child| sizes[child][side]).sum();
                sizes[at][side].saturating_sub(known)
            });
            // For each side, the entries that have no record there and how large they can have been.
            let open = [0, 1].map(|side| {
                inside
                    .iter()
                    .filter(|&&child| {
                        let node = &self.nodes[child];
                        node.sides[side].is_none() && !node.absent_is_empty
                    })
                    .map(|&child| {
                        let limit = if self.is_directory(child) {
                            DIRECTORY_BYTES
                        } else {
                            FILE_BYTES
                        };
                        (child, sizes[child][1 - side].min(limit - 1))
                    })
                    .collect::<Vec<_>>()
            });
            let most = [0, 1].map(|side| {
                let limits: u64 = open[side].iter().map(|&(_, limit)| limit).sum();
                limits.min(spare[side])
            });
            // How the rest would change if every unknown size were as large as it can be. What is
            // more than needed to bring that to zero is taken off again.
            let rest = (spare[1].cast_signed() - most[1].cast_signed())
                - (spare[0].cast_signed() - most[0].cast_signed());
            let given = [
                most[0] - rest.max(0).unsigned_abs().min(most[0]),
                most[1] - rest.min(0).unsigned_abs().min(most[1]),
            ];
            for side in 0..2 {
                share(given[side], &open[side], |child, bytes| {
                    sizes[child][side] = bytes;
                });
            }
        }
        sizes
    }
}

/// Splits `bytes` among entries in proportion to their limits, which together are at least as much.
fn share(bytes: u64, limits: &[(usize, u64)], mut give: impl FnMut(usize, u64)) {
    let total: u64 = limits.iter().map(|&(_, limit)| limit).sum();
    if total == 0 {
        return;
    }
    let (mut passed, mut given) = (0_u64, 0_u64);
    for &(entry, limit) in limits {
        passed += limit;
        let up_to_here = u128::from(bytes) * u128::from(passed) / u128::from(total);
        // At most `bytes`, so it fits.
        let up_to_here = u64::try_from(up_to_here).unwrap_or(bytes);
        give(entry, up_to_here - given);
        given = up_to_here;
    }
}

/// Puts the entries of both together. A directory comes before what is in it, because it has the lower
/// id in the database. A path that was a directory once and a file the other time is two entries.
fn merge(before: Vec<Stored>, after: Vec<Stored>) -> Vec<Node> {
    let mut rows: Vec<_> = before
        .into_iter()
        .map(|row| (When::Before, row))
        .chain(after.into_iter().map(|row| (When::After, row)))
        .collect();
    rows.sort_by_key(|&(_, (id, _))| id);

    let mut nodes: Vec<Node> = Vec::with_capacity(rows.len());
    let mut positions: HashMap<(i64, bool), usize> = HashMap::with_capacity(rows.len());
    for (when, (id, record)) in rows {
        let is_directory = matches!(record.details, Details::Directory { .. });
        let parent = record
            .parent
            .and_then(|parent| positions.get(&(parent, true)).copied());
        let at = *positions.entry((id, is_directory)).or_insert_with(|| {
            nodes.push(Node {
                parent,
                name: record.name,
                is_directory,
                sides: [None, None],
                absent_is_empty: false,
            });
            nodes.len() - 1
        });
        nodes[at].sides[when as usize] = Some((record.allocated_bytes, record.details));
        if let Some(&other) = positions.get(&(id, !is_directory)) {
            nodes[at].absent_is_empty = true;
            nodes[other].absent_is_empty = true;
        }
    }
    nodes
}
