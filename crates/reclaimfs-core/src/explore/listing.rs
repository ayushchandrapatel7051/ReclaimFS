//! The contents of one directory, sorted and in pages.

use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::OsStrExt;

use serde::{Deserialize, Serialize};

use crate::scan::{EntryInfo, Scan};
use crate::snapshots::{Change, Since};
use crate::tree::{Kind, NodeId, NodeRef};

/// An entry of a scan, with the id that further questions about it need.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// Identifies the entry in its scan.
    pub id: NodeId,
    /// If this is a mount boundary, its id at scan time.
    pub mount_id: Option<u64>,
    /// What is known about it.
    #[serde(flatten)]
    pub info: EntryInfo,
    /// How its size has changed since the snapshot that the listing is compared with. `None` without
    /// one, and for an entry that has no size of its own.
    pub change: Option<Change>,
}

/// A directory on the way from the scanned directory to another one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Crumb {
    /// Identifies the directory in its scan.
    pub id: NodeId,
    /// Its name, for display only. For the scanned directory this is the whole path.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub name: OsString,
}

/// What a listing is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SortKey {
    /// Alphabetically, without regard to upper and lower case.
    Name,
    /// By disk space in use.
    Size,
    /// By the number of files below.
    Files,
    /// By the time of the last change.
    Modified,
    /// By how much it has grown since the snapshot that the listing is compared with. What was not
    /// recorded then counts as new, and what is too small to be recorded as unknown.
    Change,
}

/// The order of a listing. What has no known value comes last in both directions: entries that were not
/// measured when sorting by size or files, and those with an unknown change when sorting by change.
/// Entries that are otherwise equal are sorted by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Sort {
    /// What to sort by.
    pub key: SortKey,
    /// Largest, newest or last in the alphabet first.
    pub descending: bool,
}

/// One page of the contents of a directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DirectoryPage {
    /// The directory itself.
    pub directory: Item,
    /// The directories above it, starting with the scanned one. Empty for the scanned directory.
    pub ancestors: Vec<Crumb>,
    /// How many entries the directory has.
    pub total: usize,
    /// Position of the first entry of this page.
    pub offset: usize,
    /// The entries of this page.
    pub items: Vec<Item>,
}

/// The sorted contents of a directory. Sorting takes most of the time, so keep the listing while the
/// user scrolls through its pages.
#[derive(Debug, Clone)]
pub struct Listing {
    directory: NodeId,
    children: Vec<NodeId>,
}

impl Listing {
    /// Sorts the contents of a directory. Returns `None` if the scan has no directory with this id.
    /// `since` is the snapshot to compare with, for the sort by change.
    #[must_use]
    pub fn new(scan: &Scan, directory: NodeId, sort: Sort, since: Option<&Since>) -> Option<Self> {
        let node = scan.tree.get(directory)?;
        if node.kind() != Kind::Directory {
            return None;
        }
        // Reading every entry once, before the sort, is much faster than reading it at every
        // comparison: the entries of a large directory are spread over the whole tree.
        let mut entries: Vec<_> = node
            .children()
            .map(|child| Entry::new(child, sort, since))
            .collect();
        entries.sort_unstable_by(|a, b| a.compare(b, sort));
        Some(Self {
            directory,
            children: entries.into_iter().map(|entry| entry.id).collect(),
        })
    }

    /// The position of an entry, counted from 0. `None` if it is not directly in this directory.
    #[must_use]
    pub fn position(&self, entry: NodeId) -> Option<usize> {
        self.children.iter().position(|&child| child == entry)
    }

    /// The entries from `offset` on, at most `limit` of them. `scan` must be the one that the listing
    /// was made from, and `since` a snapshot to compare it with.
    #[must_use]
    pub fn page(
        &self,
        scan: &Scan,
        since: Option<&Since>,
        offset: usize,
        limit: usize,
    ) -> DirectoryPage {
        let directory = scan.tree.node(self.directory);
        let mut ancestors: Vec<_> = std::iter::successors(directory.parent(), |node| node.parent())
            .map(|node| Crumb {
                id: node.id(),
                name: node.name().to_owned(),
            })
            .collect();
        ancestors.reverse();
        DirectoryPage {
            directory: item(scan, since, directory),
            ancestors,
            total: self.children.len(),
            offset,
            items: self
                .children
                .iter()
                .skip(offset)
                .take(limit)
                .map(|&id| item(scan, since, scan.tree.node(id)))
                .collect(),
        }
    }
}

fn item(scan: &Scan, since: Option<&Since>, node: NodeRef<'_>) -> Item {
    Item {
        id: node.id(),
        mount_id: scan.mounted.get(&node.id()).map(|m| m.mount_id),
        info: scan.info(node),
        change: since.and_then(|since| since.change(node)),
    }
}

/// Bytes of a name that are kept next to its value. Longer than the start that names in one
/// directory usually share.
const NAME_START: usize = 32;

/// What sorting needs to know about one entry.
struct Entry<'a> {
    /// Whether the value to sort by is unknown.
    unknown: bool,
    /// The value to sort by, turned around if the largest comes first. The same for every entry when
    /// sorting by name.
    value: u64,
    /// The start of the name in lower case. It decides most comparisons of names without reading
    /// them again, and they are spread over too much memory to be read at every comparison.
    start: [u8; NAME_START],
    name: &'a OsStr,
    id: NodeId,
}

impl<'a> Entry<'a> {
    fn new(node: NodeRef<'a>, sort: Sort, since: Option<&Since>) -> Self {
        let unmeasured = node.boundary().is_some();
        let (unknown, value) = match sort.key {
            SortKey::Name => (false, 0),
            SortKey::Size => (unmeasured, node.allocated_bytes()),
            SortKey::Files => (unmeasured, u64::from(node.file_count())),
            SortKey::Modified => (false, ordered(node.modified())),
            SortKey::Change => match since.and_then(|since| since.change(node)) {
                Some(Change::Known { bytes, .. }) => (false, ordered(bytes)),
                Some(Change::New) => (false, ordered(node.allocated_bytes().cast_signed())),
                Some(Change::Small) | None => (true, 0),
            },
        };
        Self {
            unknown,
            value: if sort.descending { !value } else { value },
            start: name_start(node.name()),
            name: node.name(),
            id: node.id(),
        }
    }

    fn compare(&self, other: &Self, sort: Sort) -> Ordering {
        (self.unknown, self.value)
            .cmp(&(other.unknown, other.value))
            .then_with(|| {
                let order = self
                    .start
                    .cmp(&other.start)
                    .then_with(|| by_name(self.name, other.name));
                if sort.key == SortKey::Name && sort.descending {
                    order.reverse()
                } else {
                    order
                }
            })
    }
}

/// A signed number as an unsigned one with the same order: the negative ones come first.
fn ordered(value: i64) -> u64 {
    value.cast_unsigned() ^ (1 << 63)
}

/// Orders names without regard to case. Names that differ only in case are ordered by their bytes.
///
/// Nothing is allocated: a directory with many entries needs many comparisons.
fn by_name(a: &OsStr, b: &OsStr) -> Ordering {
    folded(a.as_bytes())
        .cmp(folded(b.as_bytes()))
        .then_with(|| a.cmp(b))
}

/// The first bytes of a name in lower case, filled up with zeros. If two of these differ, the names
/// are in the same order.
fn name_start(name: &OsStr) -> [u8; NAME_START] {
    let bytes = folded(name.as_bytes()).flat_map(|character| {
        let mut encoded = [0; 4];
        let length = character.encode_utf8(&mut encoded).len();
        encoded.into_iter().take(length)
    });
    let mut start = [0; NAME_START];
    for (to, from) in start.iter_mut().zip(bytes) {
        *to = from;
    }
    start
}

/// The characters of a name in lower case. Bytes that are not UTF-8 count as the replacement
/// character, which is what the user sees.
fn folded(name: &[u8]) -> impl Iterator<Item = char> {
    name.utf8_chunks()
        .flat_map(|chunk| {
            let replacement = (!chunk.invalid().is_empty()).then_some(char::REPLACEMENT_CHARACTER);
            chunk.valid().chars().chain(replacement)
        })
        .flat_map(char::to_lowercase)
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Fixture, entry, since};
    use super::*;
    use crate::scan;

    const LARGEST_FIRST: Sort = Sort {
        key: SortKey::Size,
        descending: true,
    };

    fn names(page: &DirectoryPage) -> Vec<&str> {
        page.items
            .iter()
            .map(|item| item.info.name.to_str().unwrap())
            .collect()
    }

    fn raw_names(scan: &Scan, sort: Sort) -> Vec<Vec<u8>> {
        let listing = Listing::new(scan, NodeId::ROOT, sort, None).unwrap();
        let page = listing.page(scan, None, 0, usize::MAX);
        page.items
            .into_iter()
            .map(|item| item.info.name.into_encoded_bytes())
            .collect()
    }

    /// Asserts the order of the scanned directory, ascending and descending.
    fn assert_order(scan: &Scan, key: SortKey, ascending: &[&str], descending: &[&str]) {
        for (descending, expected) in [(false, ascending), (true, descending)] {
            let listing = Listing::new(scan, NodeId::ROOT, Sort { key, descending }, None).unwrap();
            let page = listing.page(scan, None, 0, usize::MAX);
            assert_eq!(names(&page), expected, "{key:?}, descending: {descending}");
        }
    }

    /// Entries whose order differs for every key, two ties and two that were not measured.
    fn mixed() -> Scan {
        let mut fixture = Fixture::new();
        let mut add = |name: &str, bytes, modified| {
            let entry = scan::Entry {
                modified,
                ..entry(Kind::File, bytes)
            };
            fixture.add(NodeId::ROOT, OsStr::new(name), &entry)
        };
        add("a", 30, -5);
        add("tie-2", 10, 7);
        add("tie-1", 10, 7);
        let many = fixture.directory(NodeId::ROOT, "many");
        fixture.file(many, "x", 1);
        fixture.file(many, "y", 1);
        let one = fixture.directory(NodeId::ROOT, "one");
        fixture.file(one, "x", 20);
        fixture.mount_point(NodeId::ROOT, "mount-b");
        fixture.mount_point(NodeId::ROOT, "mount-a");
        fixture.finish()
    }

    #[test]
    fn every_key_sorts_in_both_directions_with_ties_by_name() {
        let scan = mixed();
        assert_order(
            &scan,
            SortKey::Name,
            &["a", "many", "mount-a", "mount-b", "one", "tie-1", "tie-2"],
            &["tie-2", "tie-1", "one", "mount-b", "mount-a", "many", "a"],
        );
        // Entries that were not measured come last in both directions.
        assert_order(
            &scan,
            SortKey::Size,
            &["many", "tie-1", "tie-2", "one", "a", "mount-a", "mount-b"],
            &["a", "one", "tie-1", "tie-2", "many", "mount-a", "mount-b"],
        );
        assert_order(
            &scan,
            SortKey::Files,
            &["a", "tie-1", "tie-2", "one", "many", "mount-a", "mount-b"],
            &["many", "one", "a", "tie-1", "tie-2", "mount-a", "mount-b"],
        );
        // A time is known for every entry, and it can be before 1970.
        assert_order(
            &scan,
            SortKey::Modified,
            &["a", "many", "mount-a", "mount-b", "one", "tie-1", "tie-2"],
            &["tie-1", "tie-2", "many", "mount-a", "mount-b", "one", "a"],
        );
    }

    /// What has grown, shrunk or appeared since `before`, with entries whose change is unknown.
    fn changed() -> (Scan, Since) {
        const MIB: u64 = 1024 * 1024;
        let scan = |sizes: &[(&str, u64)]| {
            let mut fixture = Fixture::new();
            for &(name, mib) in sizes {
                fixture.file(NodeId::ROOT, name, mib * MIB);
            }
            fixture.mount_point(NodeId::ROOT, "c-mount");
            fixture.finish()
        };
        let before = scan(&[
            ("grown", 20),
            ("grown-more", 20),
            ("shrunk", 40),
            ("unchanged", 30),
        ]);
        let after = scan(&[
            ("grown", 25),
            ("grown-more", 70),
            ("shrunk", 20),
            ("unchanged", 30),
            ("new", 16),
            ("b-small", 1),
            ("d-small", 2),
        ]);
        let since = since(&before, &after);
        (after, since)
    }

    #[test]
    fn a_sort_by_change_counts_new_entries_whole_and_puts_unknown_ones_last() {
        let (scan, since) = changed();
        let ascending = [
            "shrunk",
            "unchanged",
            "grown",
            "new",
            "grown-more",
            "b-small",
            "c-mount",
            "d-small",
        ];
        let descending = [
            "grown-more",
            "new",
            "grown",
            "unchanged",
            "shrunk",
            "b-small",
            "c-mount",
            "d-small",
        ];
        for (descending, expected) in [(false, ascending), (true, descending)] {
            let sort = Sort {
                key: SortKey::Change,
                descending,
            };
            let listing = Listing::new(&scan, NodeId::ROOT, sort, Some(&since)).unwrap();
            let page = listing.page(&scan, Some(&since), 0, usize::MAX);
            assert_eq!(names(&page), expected, "descending: {descending}");
        }
    }

    #[test]
    fn without_a_snapshot_nothing_has_a_change_and_the_sort_by_change_is_by_name() {
        let (scan, _) = changed();
        let by_name = [
            "b-small",
            "c-mount",
            "d-small",
            "grown",
            "grown-more",
            "new",
            "shrunk",
            "unchanged",
        ];
        for descending in [false, true] {
            let sort = Sort {
                key: SortKey::Change,
                descending,
            };
            let listing = Listing::new(&scan, NodeId::ROOT, sort, None).unwrap();
            let page = listing.page(&scan, None, 0, usize::MAX);
            assert_eq!(names(&page), by_name);
            assert!(page.items.iter().all(|item| item.change.is_none()));
            assert_eq!(page.directory.change, None);
        }
    }

    #[test]
    fn a_page_says_how_the_directory_and_its_entries_have_changed() {
        let (scan, since) = changed();
        let listing = Listing::new(&scan, NodeId::ROOT, LARGEST_FIRST, Some(&since)).unwrap();
        let page = listing.page(&scan, Some(&since), 0, usize::MAX);
        for item in std::iter::once(&page.directory).chain(&page.items) {
            let expected = since.change(scan.tree.node(item.id));
            assert_eq!(item.change, expected, "{:?}", item.info.name);
        }
        assert!(page.directory.change.is_some());
    }

    #[test]
    fn names_are_sorted_without_regard_to_case() {
        let mut fixture = Fixture::new();
        for name in ["b", "Ab", "aB", "AB", "a", "_", "Äz", "äa", "z", "abc"] {
            fixture.file(NodeId::ROOT, name, 1);
        }
        let scan = fixture.finish();

        let ascending = ["_", "a", "AB", "Ab", "aB", "abc", "b", "z", "äa", "Äz"];
        let descending: Vec<_> = ascending.iter().rev().copied().collect();
        assert_order(&scan, SortKey::Name, &ascending, &descending);
        // Ties of another key use the same order, whatever the direction.
        for descending in [false, true] {
            let sort = Sort {
                key: SortKey::Size,
                descending,
            };
            assert_eq!(
                raw_names(&scan, sort),
                ascending.map(|name| name.as_bytes().to_vec())
            );
        }
    }

    #[test]
    fn names_that_start_alike_for_long_are_told_apart_further_on() {
        let mut fixture = Fixture::new();
        let start = "a-very-long-name-that-many-files-share-";
        // The second start ends in the middle of a character.
        let cut = format!("{}é", "b".repeat(NAME_START - 1));
        let expected = [
            format!("{start}1"),
            format!("{start}2"),
            format!("{start}B"),
            format!("{start}c"),
            format!("{cut}1"),
            format!("{cut}2"),
        ];
        for name in expected.iter().rev() {
            fixture.file(NodeId::ROOT, name, 1);
        }
        let scan = fixture.finish();

        let sort = Sort {
            key: SortKey::Name,
            descending: false,
        };
        assert_eq!(raw_names(&scan, sort), expected.map(String::into_bytes));
    }

    #[test]
    fn names_that_are_not_utf_8_have_a_fixed_order() {
        // Both show as `x` and a replacement character, so only their bytes tell them apart.
        let expected: [&[u8]; 5] = [b"X", b"x\xc3\xa9", b"X\xff", b"x\xfe", b"x\xff"];
        for reversed in [false, true] {
            let mut order = expected;
            if reversed {
                order.reverse();
            }
            let mut fixture = Fixture::new();
            for name in order {
                fixture.add(NodeId::ROOT, OsStr::from_bytes(name), &entry(Kind::File, 1));
            }
            let scan = fixture.finish();

            let sort = Sort {
                key: SortKey::Name,
                descending: false,
            };
            assert_eq!(raw_names(&scan, sort), expected);
        }
    }

    #[test]
    fn names_compare_like_their_lower_case_forms() {
        let names: [&[u8]; 16] = [
            b"",
            b"a",
            b"A",
            b"a\xff",
            b"ab",
            b"a_",
            b"a\xc3\x84",
            b"a\xc3\xa4",
            b"aZ",
            b"\xc3\x89",
            b"\xef\xbf\xbd",
            b"\xff",
            b"a\xc3",
            b"a\xe2\x82",
            b"a\xe2\x82\xac",
            b"a\x82",
        ];
        let key = |name: &[u8]| {
            let lower = String::from_utf8_lossy(name).to_lowercase();
            (lower, name.to_vec())
        };
        for a in names {
            for b in names {
                let (name_a, name_b) = (OsStr::from_bytes(a), OsStr::from_bytes(b));
                let expected = key(a).cmp(&key(b));
                assert_eq!(by_name(name_a, name_b), expected, "{a:?} and {b:?}");
                let start = name_start(name_a).cmp(&name_start(name_b));
                assert!(
                    start == Ordering::Equal || start == expected,
                    "{a:?} and {b:?}"
                );
            }
        }
    }

    #[test]
    fn pages_join_without_gaps_or_repeats() {
        let mut fixture = Fixture::new();
        for number in 0..10 {
            fixture.file(NodeId::ROOT, &format!("file-{number}"), number % 3);
        }
        let scan = fixture.finish();
        let listing = Listing::new(&scan, NodeId::ROOT, LARGEST_FIRST, None).unwrap();
        let whole = listing.page(&scan, None, 0, usize::MAX);

        let mut joined = Vec::new();
        for offset in (0..10).step_by(3) {
            let page = listing.page(&scan, None, offset, 3);
            assert_eq!((page.total, page.offset), (10, offset));
            joined.extend(page.items);
        }
        assert_eq!(joined, whole.items);
    }

    #[test]
    fn the_position_of_an_entry_is_its_place_in_the_pages() {
        let mut fixture = Fixture::new();
        let folder = fixture.directory(NodeId::ROOT, "folder");
        let inside = fixture.file(folder, "inside", 1);
        fixture.file(NodeId::ROOT, "large", 3);
        fixture.file(NodeId::ROOT, "medium", 2);
        let scan = fixture.finish();

        let listing = Listing::new(&scan, NodeId::ROOT, LARGEST_FIRST, None).unwrap();
        let page = listing.page(&scan, None, 0, usize::MAX);
        assert_eq!(names(&page), ["large", "medium", "folder"]);
        for (index, item) in page.items.iter().enumerate() {
            assert_eq!(listing.position(item.id), Some(index));
        }
        assert_eq!(listing.position(inside), None);
        assert_eq!(listing.position(NodeId::ROOT), None);
    }

    #[test]
    fn a_page_beyond_the_end_or_of_no_entries_still_describes_the_directory() {
        let mut fixture = Fixture::new();
        fixture.file(NodeId::ROOT, "video", 5);
        let scan = fixture.finish();
        let listing = Listing::new(&scan, NodeId::ROOT, LARGEST_FIRST, None).unwrap();

        for (offset, limit) in [(1, 10), (usize::MAX, usize::MAX), (0, 0)] {
            let page = listing.page(&scan, None, offset, limit);
            assert!(page.items.is_empty(), "{offset}, {limit}");
            assert_eq!((page.total, page.offset), (1, offset));
            assert_eq!(page.directory.id, NodeId::ROOT);
            assert_eq!(page.directory.info.allocated_bytes, 5);
        }
    }

    #[test]
    fn the_ancestors_start_with_the_scanned_directory() {
        let mut fixture = Fixture::new();
        let web = fixture.directory(NodeId::ROOT, "web-app");
        let source = fixture.directory(web, "src");
        let deep = fixture.directory(source, "bin");
        let scan = fixture.finish();
        let ancestors = |directory| {
            let listing = Listing::new(&scan, directory, LARGEST_FIRST, None).unwrap();
            listing.page(&scan, None, 0, 10).ancestors
        };
        let crumb = |id, name: &str| Crumb {
            id,
            name: name.into(),
        };

        let expected = [
            crumb(NodeId::ROOT, "/data"),
            crumb(web, "web-app"),
            crumb(source, "src"),
        ];
        assert_eq!(ancestors(deep), expected);
        assert_eq!(ancestors(NodeId::ROOT), []);
    }

    #[test]
    fn only_directories_of_the_scan_can_be_listed() {
        let mut larger = Fixture::new();
        larger.file(NodeId::ROOT, "a", 1);
        let unknown = larger.file(NodeId::ROOT, "b", 1);
        let mut fixture = Fixture::new();
        let file = fixture.file(NodeId::ROOT, "video", 5);
        let scan = fixture.finish();

        assert!(Listing::new(&scan, file, LARGEST_FIRST, None).is_none());
        assert!(Listing::new(&scan, unknown, LARGEST_FIRST, None).is_none());
    }

    #[test]
    fn an_empty_directory_has_an_empty_page() {
        let mut fixture = Fixture::new();
        let empty = fixture.directory(NodeId::ROOT, "empty");
        let scan = fixture.finish();

        let page = Listing::new(&scan, empty, LARGEST_FIRST, None)
            .unwrap()
            .page(&scan, None, 0, 10);
        assert_eq!((page.total, page.items.len()), (0, 0));
        assert_eq!(page.directory.id, empty);
    }
}
