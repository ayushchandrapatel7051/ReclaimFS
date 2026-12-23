//! How much space directories use, and how much of it comes back when they are removed.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

use crate::scan::Scan;
use crate::tree::{Kind, LinkedFile, NodeId, NodeRef};

/// What the filesystem gets back if something is removed.
///
/// An unknown amount is a value of its own, so that it cannot be added up as zero by accident.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(tag = "type", content = "bytes", rename_all = "camelCase")]
pub enum Reclaimable {
    /// This many bytes.
    Exact(u64),
    /// This many bytes or more, because a part could not be measured.
    AtLeast(u64),
    /// This many bytes or less. The filesystem may compress files, keep small ones with its records, or
    /// share their blocks with files elsewhere, and the sizes show none of that.
    AtMost(u64),
    /// Nobody can tell.
    Unknown,
}

impl Reclaimable {
    /// The number in it, to sort by it. What the number means depends on the kind.
    #[must_use]
    pub fn bytes(self) -> Option<u64> {
        match self {
            Self::Exact(bytes) | Self::AtLeast(bytes) | Self::AtMost(bytes) => Some(bytes),
            Self::Unknown => None,
        }
    }

    /// The bytes that come back for certain, if that can be told.
    #[must_use]
    pub fn certain_bytes(self) -> Option<u64> {
        match self {
            Self::Exact(bytes) | Self::AtLeast(bytes) => Some(bytes),
            Self::AtMost(_) | Self::Unknown => None,
        }
    }

    /// The same amount as an upper limit. Nothing stays nothing.
    #[must_use]
    pub fn at_most(self) -> Self {
        match self {
            Self::Exact(0) => self,
            Self::Exact(bytes) | Self::AtMost(bytes) => Self::AtMost(bytes),
            Self::AtLeast(_) | Self::Unknown => Self::Unknown,
        }
    }

    /// All of them together, if no file is part of two.
    #[must_use]
    pub fn total(amounts: impl IntoIterator<Item = Self>) -> Self {
        let (mut bytes, mut can_be_more, mut can_be_less) = (0_u64, false, false);
        for amount in amounts {
            can_be_more |= matches!(amount, Self::AtLeast(_) | Self::Unknown);
            can_be_less |= matches!(amount, Self::AtMost(_));
            bytes = bytes.saturating_add(amount.bytes().unwrap_or(0));
        }
        match (can_be_more, can_be_less) {
            (false, false) => Self::Exact(bytes),
            (false, true) => Self::AtMost(bytes),
            // "At least nothing" would say as little.
            (true, false) if bytes > 0 => Self::AtLeast(bytes),
            (true, _) => Self::Unknown,
        }
    }
}

/// What the filesystem gets back if all these directories and files are removed together.
///
/// A file with several names counts only if all of them are removed, wherever they are. An entry that
/// lies in another one of the selection counts once.
#[must_use]
pub fn reclaimable(scan: &Scan, selection: impl IntoIterator<Item = NodeId>) -> Reclaimable {
    let selected: HashSet<_> = selection.into_iter().collect();
    let mut tally = Tally::default();
    for &id in &selected {
        let node = scan.tree.node(id);
        if !node.ancestors().any(|above| selected.contains(&above.id())) {
            tally.add(node);
        }
    }
    tally.freed(scan)
}

/// Adds up entries that do not lie in each other.
#[derive(Debug, Default)]
pub(super) struct Tally {
    /// Space of everything that has a single name.
    single: u64,
    /// The files with several names, and how many of them were in what was added.
    linked: HashMap<u32, (LinkedFile, u64)>,
    linked_bytes: u64,
    incomplete: bool,
}

impl Tally {
    /// Adds an entry with everything below it. Returns how much more space is in use because of it: a
    /// file that was there already under another name uses none.
    pub(super) fn add(&mut self, node: NodeRef<'_>) -> u64 {
        let before = self.used();
        self.incomplete |= !node.is_complete() || node.boundary().is_some();
        // The size of a file with several names is part of the total only at one of them, and that one
        // can be anywhere. So these files are taken out of the total and counted by themselves.
        let mut single = node.allocated_bytes();
        if node.holds_hard_links() {
            let mut below = node.descendants();
            let mut next = Some(node);
            while let Some(entry) = next {
                if let Some(file) = entry.linked_file() {
                    single = single.saturating_sub(entry.allocated_bytes());
                    self.add_name(file);
                } else if entry.kind() == Kind::Directory && !entry.holds_hard_links() {
                    below.skip_contents();
                }
                next = below.next();
            }
        }
        self.single = self.single.saturating_add(single);
        self.used() - before
    }

    /// Adds one entry without what is in it, for a directory of which only some entries are wanted.
    /// Returns the same as [`Self::add`].
    pub(super) fn add_entry(&mut self, node: NodeRef<'_>) -> u64 {
        let before = self.used();
        // What could not be read further down is for those entries to say.
        self.incomplete |= node.is_unreadable() || node.boundary().is_some();
        if let Some(file) = node.linked_file() {
            self.add_name(file);
        } else {
            let below = node.children().map(NodeRef::allocated_bytes);
            let own = node
                .allocated_bytes()
                .saturating_sub(below.fold(0, u64::saturating_add));
            self.single = self.single.saturating_add(own);
        }
        self.used() - before
    }

    fn add_name(&mut self, file: LinkedFile) {
        let (_, names) = self.linked.entry(file.number).or_insert((file, 0));
        if *names == 0 {
            self.linked_bytes = self.linked_bytes.saturating_add(file.allocated_bytes);
        }
        *names += 1;
    }

    /// The space that everything added so far uses. A file with several names counts once.
    pub(super) fn used(&self) -> u64 {
        self.single.saturating_add(self.linked_bytes)
    }

    /// The part of it that comes back when all of it is removed from the filesystem of this scan.
    pub(super) fn freed(&self, scan: &Scan) -> Reclaimable {
        if scan.can_share_blocks() {
            self.listed().at_most()
        } else {
            self.listed()
        }
    }

    /// The same as the sizes say, which is right if every file has blocks of its own.
    pub(super) fn listed(&self) -> Reclaimable {
        let linked = self
            .linked
            .values()
            .filter(|(file, names)| *names >= file.names)
            .fold(0, |sum: u64, (file, _)| {
                sum.saturating_add(file.allocated_bytes)
            });
        let bytes = self.single.saturating_add(linked);
        if self.incomplete {
            Reclaimable::AtLeast(bytes)
        } else {
            Reclaimable::Exact(bytes)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::Sample;
    use super::*;
    use crate::tree::ScanTree;

    /// Two projects whose packages are hard links into a store, as pnpm makes them.
    fn linked_packages() -> Sample {
        let big = "x".repeat(100_000);
        let sample = Sample::new(&[
            ("store/shared", &big),
            ("store/unused", &big),
            ("web-app/node_modules/own", &big),
            ("ml-lab/node_modules/", ""),
        ]);
        for project in ["web-app", "ml-lab"] {
            let link = sample.path().join(project).join("node_modules/shared");
            std::fs::hard_link(sample.path().join("store/shared"), link).unwrap();
        }
        sample
    }

    fn at<'a>(tree: &'a ScanTree, sample: &Sample, path: &str) -> NodeRef<'a> {
        tree.find(&sample.path().join(path)).unwrap()
    }

    /// The space of one file of the sample, and of a directory without its contents.
    fn blocks(scan: &Scan, sample: &Sample) -> (u64, u64) {
        let file = at(&scan.tree, sample, "store/unused").allocated_bytes();
        let directory = at(&scan.tree, sample, "store").allocated_bytes()
            - at(&scan.tree, sample, "store")
                .children()
                .map(NodeRef::allocated_bytes)
                .sum::<u64>();
        (file, directory)
    }

    #[test]
    fn a_linked_file_comes_back_only_with_all_of_its_names() {
        let sample = linked_packages();
        let scan = sample.scan();
        let (file, directory) = blocks(&scan, &sample);
        let freed = |paths: &[&str]| {
            let ids = paths.iter().map(|path| at(&scan.tree, &sample, path).id());
            reclaimable(&scan, ids)
        };
        let [store, web, ml] = ["store", "web-app/node_modules", "ml-lab/node_modules"];
        assert_eq!(freed(&[ml]), Reclaimable::Exact(directory));
        assert_eq!(freed(&[web]), Reclaimable::Exact(directory + file));
        assert_eq!(freed(&[store]), Reclaimable::Exact(directory + file));
        assert_eq!(
            freed(&[store, web]),
            Reclaimable::Exact(2 * (directory + file))
        );
        assert_eq!(
            freed(&[store, web, ml]),
            Reclaimable::Exact(3 * directory + 3 * file)
        );
        assert_eq!(freed(&["store/shared"]), Reclaimable::Exact(0));
        assert_eq!(freed(&[]), Reclaimable::Exact(0));
    }

    #[test]
    fn something_inside_another_part_of_the_selection_counts_once() {
        let sample = linked_packages();
        let scan = sample.scan();
        let id = |path| at(&scan.tree, &sample, path).id();
        let whole = reclaimable(&scan, [NodeId::ROOT]);
        assert_eq!(
            whole,
            Reclaimable::Exact(scan.tree.root().allocated_bytes())
        );
        let nested = [
            id("store/shared"),
            NodeId::ROOT,
            id("web-app"),
            NodeId::ROOT,
        ];
        assert_eq!(reclaimable(&scan, nested), whole);
    }

    #[test]
    fn each_directory_uses_a_linked_file_but_together_they_use_it_once() {
        let sample = linked_packages();
        let scan = sample.scan();
        let (file, directory) = blocks(&scan, &sample);
        let add = |tally: &mut Tally, path| tally.add(at(&scan.tree, &sample, path));
        let mut alone = Tally::default();
        assert_eq!(add(&mut alone, "ml-lab/node_modules"), directory + file);
        let mut both = Tally::default();
        assert_eq!(add(&mut both, "web-app/node_modules"), directory + 2 * file);
        assert_eq!(add(&mut both, "ml-lab/node_modules"), directory);
        assert_eq!(both.used(), 2 * directory + 2 * file);
        assert_eq!(both.freed(&scan), Reclaimable::Exact(2 * directory + file));
    }

    #[test]
    fn two_names_in_one_directory_are_one_file() {
        let sample = Sample::new(&[("cache/a", &"x".repeat(100_000))]);
        let link = |name| sample.path().join("cache").join(name);
        std::fs::hard_link(link("a"), link("b")).unwrap();
        let scan = sample.scan();
        let cache = at(&scan.tree, &sample, "cache");
        let mut tally = Tally::default();
        assert_eq!(tally.add(cache), cache.allocated_bytes());
        assert_eq!(
            tally.freed(&scan),
            Reclaimable::Exact(cache.allocated_bytes())
        );
    }

    #[test]
    fn entries_added_one_by_one_add_up_to_the_directory() {
        let sample = linked_packages();
        let scan = sample.scan();
        let mut tally = Tally::default();
        let root = scan.tree.root();
        let each: u64 = std::iter::once(root)
            .chain(root.descendants())
            .map(|node| tally.add_entry(node))
            .sum();
        assert_eq!(each, root.allocated_bytes());
        assert_eq!(
            tally.freed(&scan),
            Reclaimable::Exact(root.allocated_bytes())
        );
    }

    #[test]
    fn where_blocks_can_be_shared_or_compressed_the_size_is_an_upper_limit() {
        let sample = linked_packages();
        let mut scan = sample.scan();
        let id = at(&scan.tree, &sample, "web-app/node_modules").id();
        let nothing = at(&scan.tree, &sample, "store/shared").id();
        let Reclaimable::Exact(bytes) = reclaimable(&scan, [id]) else {
            panic!("the sample is on a filesystem of which the sizes are true");
        };
        scan.file_system = Some("btrfs".to_owned());
        assert_eq!(reclaimable(&scan, [id]), Reclaimable::AtMost(bytes));
        assert_eq!(reclaimable(&scan, [nothing]), Reclaimable::Exact(0));
    }

    #[test]
    fn a_total_says_no_more_than_its_parts() {
        use Reclaimable::{AtLeast, AtMost, Exact, Unknown};
        for (parts, total) in [
            (vec![], Exact(0)),
            (vec![Exact(2), Exact(3)], Exact(5)),
            (vec![Exact(2), AtLeast(3)], AtLeast(5)),
            (vec![Exact(2), Unknown], AtLeast(2)),
            (vec![Exact(0), Unknown], Unknown),
            (vec![Exact(2), AtMost(3)], AtMost(5)),
            (vec![AtLeast(2), AtMost(3)], Unknown),
            (vec![AtMost(2), Unknown], Unknown),
        ] {
            assert_eq!(Reclaimable::total(parts.clone()), total, "{parts:?}");
        }
        assert_eq!(AtMost(3).certain_bytes(), None);
        assert_eq!(AtLeast(3).at_most(), Unknown);
    }

    #[test]
    fn an_unknown_amount_is_not_zero() {
        assert_eq!(Reclaimable::Unknown.bytes(), None);
        let json = |amount| serde_json::to_string(&amount).unwrap();
        assert_eq!(
            json(Reclaimable::AtLeast(5)),
            r#"{"type":"atLeast","bytes":5}"#
        );
        assert_eq!(json(Reclaimable::Unknown), r#"{"type":"unknown"}"#);
    }
}
