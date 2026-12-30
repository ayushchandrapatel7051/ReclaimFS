//! Looks files up in their groups, for a plan that removes single copies.

use crate::detect::Reclaimable;
use crate::scan::Scan;
use crate::tree::NodeId;

use super::Duplicates;
use super::report::outside_names;
use super::savings::{self, Removal};

impl Duplicates {
    /// The groups. Each is a list of files, and each file a list of its names in the scan, the one
    /// that carries its size first.
    pub(crate) fn file_names(&self) -> impl Iterator<Item = Vec<Vec<NodeId>>> {
        self.groups.iter().map(|group| {
            let copies = group.copies.iter();
            copies
                .map(|copy| {
                    let others = copy.other_names.iter();
                    std::iter::once(copy.file).chain(others.copied()).collect()
                })
                .collect()
        })
    }

    /// What certainly comes back if these files of a group are removed under all of their names and
    /// all others stay. Both numbers are positions in what [`Self::file_names`] gives.
    pub(crate) fn freed_by(&self, scan: &Scan, group: usize, removed: &[usize]) -> Reclaimable {
        let Some(group) = self.groups.get(group) else {
            return Reclaimable::Unknown;
        };
        let copies: Vec<_> = group
            .copies
            .iter()
            .enumerate()
            .map(|(position, copy)| Removal {
                device: scan.tree.device(copy.file),
                blocks: copy.blocks,
                has_names_elsewhere: outside_names(scan, copy) > 0,
                is_protected: !removed.contains(&position),
            })
            .collect();
        savings::reclaimable(&copies)
    }
}
