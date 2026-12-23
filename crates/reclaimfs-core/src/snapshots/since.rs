//! How the entries of a scan have changed since an earlier one.

use std::collections::HashMap;
use std::ffi::OsStr;

use serde::Serialize;

use super::{
    DIRECTORY_BYTES, Details, FILE_BYTES, Record, SeriesKey, Snapshot, SnapshotError, SnapshotId,
};
use crate::scan::Scan;
use crate::store::Store;
use crate::tree::{Kind, NodeId, NodeRef};

/// How the size of an entry has changed since an earlier scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Change {
    /// Its size was recorded.
    #[serde(rename_all = "camelCase")]
    Known {
        /// How much it has grown. Negative if it has shrunk.
        bytes: i64,
        /// Whether both sizes are exact. If not, something in it could not be read then or now.
        exact: bool,
    },
    /// It was not there, or too small to be recorded. It is not small now.
    New,
    /// It is too small to be recorded, and was so then, if it was there.
    Small,
}

/// An earlier snapshot, next to a scan of the same series.
#[derive(Debug)]
pub struct Since {
    snapshot: Snapshot,
    /// What is in the scan and was recorded then: how large it was, and whether that is exact.
    before: HashMap<NodeId, (u64, bool)>,
}

impl Since {
    /// Reads an earlier snapshot and finds its entries in the scan.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no such snapshot, if it is not of the same series as the scan, or
    /// if the database cannot be read.
    pub fn new(store: &Store, snapshot: SnapshotId, scan: &Scan) -> Result<Self, SnapshotError> {
        let (snapshot, key, records) = store
            .snapshot_with_records(snapshot)?
            .ok_or(SnapshotError::Unknown(snapshot))?;
        if key != SeriesKey::of(scan) {
            return Err(SnapshotError::OtherSeries(snapshot.id));
        }
        // What was recorded in each directory, by the id of its path in the database, so that the
        // entries of a directory are looked at only once, however many of them were recorded.
        let mut recorded: HashMap<i64, HashMap<&OsStr, _>> = HashMap::new();
        let mut open = Vec::new();
        let mut before = HashMap::new();
        for (id, record) in &records {
            if let Some(parent) = record.parent {
                let entries = recorded.entry(parent).or_default();
                entries.insert(record.name.as_os_str(), (*id, record));
            } else {
                let root = scan.tree.root();
                open.push((*id, root));
                before.insert(root.id(), size_and_exactness(record));
            }
        }
        while let Some((id, directory)) = open.pop() {
            let Some(entries) = recorded.get(&id) else {
                continue;
            };
            for node in directory.children() {
                let Some(&(id, record)) = entries.get(node.name()) else {
                    continue;
                };
                let kind = match record.details {
                    Details::Directory { .. } => Kind::Directory,
                    Details::File { .. } => Kind::File,
                };
                if node.kind() == kind {
                    before.insert(node.id(), size_and_exactness(record));
                    open.push((id, node));
                }
            }
        }
        Ok(Self { snapshot, before })
    }

    /// The earlier snapshot.
    #[must_use]
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// How an entry of the scan has changed. `None` if it has no size: because it was not measured, or
    /// because another name of the same file carries it.
    ///
    /// The change is that of the size as the two scans counted it, under this path. A file with several
    /// hard links has its size on the first of its names, sorted by path. If a name that comes first
    /// was added or removed, that size has moved: the name that carries it now is [`Change::New`], the
    /// directory around it has grown and the directory that lost it has shrunk by as much, although
    /// nothing was written. Both names are marked as hard-linked, and the one without a size as
    /// counted elsewhere. A renamed file is new in the same way.
    ///
    /// What could not be read then, or was a mount point then, also counts as not recorded.
    #[must_use]
    pub fn change(&self, node: NodeRef<'_>) -> Option<Change> {
        if node.boundary().is_some() || node.is_counted_elsewhere() {
            return None;
        }
        let now = node.allocated_bytes();
        if let Some(&(before, exact)) = self.before.get(&node.id()) {
            return Some(Change::Known {
                bytes: now.cast_signed().saturating_sub(before.cast_signed()),
                exact: exact && node.is_complete(),
            });
        }
        let recorded_from = if node.kind() == Kind::Directory {
            DIRECTORY_BYTES
        } else {
            FILE_BYTES
        };
        Some(if now >= recorded_from {
            Change::New
        } else {
            Change::Small
        })
    }
}

/// What [`Since`] keeps of a record. The size of a file is always exact.
fn size_and_exactness<Parent, Name>(record: &Record<Parent, Name>) -> (u64, bool) {
    let exact = match record.details {
        Details::Directory { complete, .. } => complete,
        Details::File { .. } => true,
    };
    (record.allocated_bytes, exact)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;
    use crate::explore::testing::{Fixture, Saved, entry, since};
    use crate::scan::Entry;

    const MIB: u64 = 1024 * 1024;

    fn known(bytes: i64) -> Change {
        Change::Known { bytes, exact: true }
    }

    fn mib(count: i64) -> i64 {
        count * 1024 * 1024
    }

    /// Asserts the change of each path below the scanned directory.
    fn assert_changes(since: &Since, scan: &Scan, expected: &[(&str, Option<Change>)]) {
        for &(path, change) in expected {
            let path = std::path::Path::new("/data").join(path);
            let node = scan.tree.find(&path).unwrap();
            assert_eq!(since.change(node), change, "{}", path.display());
        }
    }

    /// A scan with these files in the scanned directory.
    fn files(files: &[(&str, u64)]) -> Scan {
        let mut fixture = Fixture::new();
        for &(name, bytes) in files {
            fixture.file(NodeId::ROOT, name, bytes);
        }
        fixture.finish()
    }

    #[test]
    fn a_file_is_compared_with_the_size_that_was_recorded() {
        let before = files(&[
            ("grown", 20 * MIB),
            ("shrunk", 30 * MIB),
            ("unchanged", 20 * MIB),
            ("small-now", 20 * MIB),
            ("large-now", MIB),
            ("small", MIB),
            ("at-the-limit", FILE_BYTES),
        ]);
        let after = files(&[
            ("grown", 30 * MIB),
            ("shrunk", 20 * MIB),
            ("unchanged", 20 * MIB),
            ("small-now", MIB),
            ("large-now", 20 * MIB),
            ("small", 2 * MIB),
            ("at-the-limit", FILE_BYTES),
            ("appeared", FILE_BYTES),
            ("appeared-small", FILE_BYTES - 1),
        ]);
        assert_changes(
            &since(&before, &after),
            &after,
            &[
                ("grown", Some(known(mib(10)))),
                ("shrunk", Some(known(mib(-10)))),
                ("unchanged", Some(known(0))),
                // Its size now is known exactly, although a snapshot would not hold it.
                ("small-now", Some(known(mib(-19)))),
                ("large-now", Some(Change::New)),
                ("small", Some(Change::Small)),
                ("at-the-limit", Some(known(0))),
                ("appeared", Some(Change::New)),
                ("appeared-small", Some(Change::Small)),
            ],
        );
    }

    #[test]
    fn a_directory_is_recorded_from_a_smaller_size_than_a_file() {
        let mut fixture = Fixture::new();
        let grown = fixture.directory(NodeId::ROOT, "grown");
        fixture.file(grown, "a", 2 * MIB);
        let deeper = fixture.directory(grown, "deeper");
        fixture.file(deeper, "a", 2 * MIB);
        let before = fixture.finish();

        let mut fixture = Fixture::new();
        let grown = fixture.directory(NodeId::ROOT, "grown");
        fixture.file(grown, "a", 2 * MIB);
        let deeper = fixture.directory(grown, "deeper");
        fixture.file(deeper, "a", 5 * MIB);
        let appeared = fixture.directory(NodeId::ROOT, "appeared");
        fixture.file(appeared, "a", DIRECTORY_BYTES);
        let small = fixture.directory(NodeId::ROOT, "small");
        fixture.file(small, "a", DIRECTORY_BYTES - 1);
        let after = fixture.finish();

        assert_changes(
            &since(&before, &after),
            &after,
            &[
                // The scanned directory itself.
                ("", Some(known(mib(5) - 1))),
                ("grown", Some(known(mib(3)))),
                ("grown/deeper", Some(known(mib(3)))),
                // Files below the limit for files are not recorded, whatever their directory is.
                ("grown/deeper/a", Some(Change::Small)),
                ("appeared", Some(Change::New)),
                ("small", Some(Change::Small)),
            ],
        );
    }

    #[test]
    fn the_scanned_directory_is_recorded_however_small_it_is() {
        let (before, after) = (files(&[("a", 1)]), files(&[("a", 3)]));
        assert_changes(&since(&before, &after), &after, &[("", Some(known(2)))]);
    }

    #[test]
    fn what_could_not_be_read_then_or_now_is_not_exact() {
        let scan = |unreadable: &str| {
            let mut fixture = Fixture::new();
            for name in ["then", "now", "never"] {
                let directory = fixture.directory(NodeId::ROOT, name);
                fixture.file(directory, "a", 2 * MIB);
                if name == unreadable {
                    fixture.mark_unreadable(directory);
                }
            }
            fixture.finish()
        };
        let (before, after) = (scan("then"), scan("now"));
        let inexact = Some(Change::Known {
            bytes: 0,
            exact: false,
        });
        assert_changes(
            &since(&before, &after),
            &after,
            &[
                ("then", inexact),
                ("now", inexact),
                ("never", Some(known(0))),
                // Everything around them is a lower limit as well.
                ("", inexact),
            ],
        );
    }

    #[test]
    fn a_directory_that_is_a_file_now_and_the_reverse_were_not_recorded() {
        let mut fixture = Fixture::new();
        fixture.file(NodeId::ROOT, "was-file", 20 * MIB);
        let directory = fixture.directory(NodeId::ROOT, "was-directory");
        fixture.file(directory, "a", 20 * MIB);
        let before = fixture.finish();

        let mut fixture = Fixture::new();
        let directory = fixture.directory(NodeId::ROOT, "was-file");
        fixture.file(directory, "a", 20 * MIB);
        fixture.file(NodeId::ROOT, "was-directory", 2 * MIB);
        let after = fixture.finish();

        assert_changes(
            &since(&before, &after),
            &after,
            &[
                ("was-file", Some(Change::New)),
                ("was-file/a", Some(Change::New)),
                ("was-directory", Some(Change::Small)),
            ],
        );
    }

    #[test]
    fn what_has_no_size_of_its_own_has_no_change() {
        let scan = || {
            let mut fixture = Fixture::new();
            fixture.mount_point(NodeId::ROOT, "disk");
            fixture.excluded_file(NodeId::ROOT, "excluded");
            let linked = Entry {
                inode: 7,
                links: 2,
                ..entry(Kind::File, 20 * MIB)
            };
            fixture.add(NodeId::ROOT, OsStr::new("first"), &linked);
            fixture.add(NodeId::ROOT, OsStr::new("second"), &linked);
            fixture.finish()
        };
        let (before, after) = (scan(), scan());
        assert_changes(
            &since(&before, &after),
            &after,
            &[
                ("disk", None),
                ("excluded", None),
                ("first", Some(known(0))),
                ("second", None),
            ],
        );
    }

    /// Nothing is written here, only a second name is added that comes first.
    #[test]
    fn the_size_of_a_hard_linked_file_moves_to_a_name_that_comes_first() {
        let scan = |names: &[&str]| {
            let mut fixture = Fixture::new();
            let linked = Entry {
                inode: 7,
                links: names.len() as u64,
                ..entry(Kind::File, 20 * MIB)
            };
            for directory in ["a", "b"] {
                let id = fixture.directory(NodeId::ROOT, directory);
                if names.contains(&directory) {
                    fixture.add(id, OsStr::new("file"), &linked);
                }
            }
            fixture.finish()
        };
        let (one, both) = (scan(&["b"]), scan(&["a", "b"]));

        assert_changes(
            &since(&one, &both),
            &both,
            &[
                ("", Some(known(0))),
                ("a/file", Some(Change::New)),
                ("a", Some(Change::New)),
                ("b/file", None),
                ("b", Some(known(mib(-20)))),
            ],
        );
        // And back again.
        assert_changes(
            &since(&both, &one),
            &one,
            &[
                ("", Some(known(0))),
                ("a", Some(known(mib(-20)))),
                ("b/file", Some(Change::New)),
                ("b", Some(Change::New)),
            ],
        );
    }

    #[test]
    fn only_a_snapshot_of_the_same_series_can_be_compared_with() {
        let saved = Saved::new(&files(&[]));
        let mut other = files(&[]);
        other.left_out = [1; 32];
        let result = Since::new(&saved.store, saved.snapshot, &other);
        assert!(matches!(result, Err(SnapshotError::OtherSeries(id)) if id == saved.snapshot));

        let unknown = SnapshotId(saved.snapshot.0 + 1);
        let result = Since::new(&saved.store, unknown, &files(&[]));
        assert!(matches!(result, Err(SnapshotError::Unknown(id)) if id == unknown));
    }

    #[test]
    fn it_says_which_snapshot_it_compares_with() {
        let saved = Saved::new(&files(&[]));
        let since = Since::new(&saved.store, saved.snapshot, &files(&[])).unwrap();
        assert_eq!(since.snapshot().id, saved.snapshot);
    }
}
