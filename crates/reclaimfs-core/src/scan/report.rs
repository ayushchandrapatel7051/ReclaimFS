//! A finished scan in a form that can be shown, printed or sent to the user interface.

use std::ffi::OsString;
use std::path::PathBuf;

use serde::Serialize;

use super::{Mounted, Scan};
use crate::tree::{Boundary, Kind, NodeRef};

/// What a scan found. The command line prints it as JSON, and the desktop app receives the same
/// fields. Paths are for display only: bytes that are not valid UTF-8 are replaced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    /// The scanned directory, with symlinks resolved.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub root: PathBuf,
    /// Disk space in use, including the directories themselves. Every hard-linked file counts once.
    pub allocated_bytes: u64,
    /// Sum of the lengths of all files and symlinks.
    pub apparent_bytes: u64,
    /// Everything that is not a directory. Every name of a hard-linked file counts, and entries at a
    /// boundary do not.
    pub file_count: u32,
    /// Directories, including the scanned one and leaving out those at a boundary.
    pub directory_count: u32,
    /// Whether every directory could be read. If not, the sizes are lower limits.
    pub complete: bool,
    /// How many directories could not be read completely.
    pub unreadable_count: usize,
    /// Those directories and the reasons, sorted by path.
    pub unreadable: Vec<UnreadableDirectory>,
    /// How many files and directories were left out because the user excluded them. Their sizes are not
    /// known.
    pub excluded_count: usize,
    /// What the volume says is in use. Known only if the scanned directory is a whole volume.
    pub volume: Option<VolumeUsage>,
    /// Entries that disappeared while the scan ran. That is normal on a system in use.
    pub vanished_count: u64,
    /// The largest entries directly inside the scanned directory, largest first.
    pub largest: Vec<EntryInfo>,
    /// How long the scan took, in milliseconds.
    pub elapsed_ms: u64,
}

/// The space that a scanned volume has in use, next to what the scan found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct VolumeUsage {
    /// Space in use on the volume when the scan ended.
    pub used_bytes: u64,
    /// The part of it that the scan did not find. `None` if the scan found more than is in use, which
    /// happens when copies of a file share their space.
    pub missing_bytes: Option<u64>,
}

/// A directory whose contents could not be read completely.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UnreadableDirectory {
    /// The directory.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub path: PathBuf,
    /// What the system reported.
    pub reason: String,
}

/// What is known about one entry of a scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct EntryInfo {
    /// Its name, for display only. For the scanned directory this is the whole path.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub name: OsString,
    /// What the entry is.
    pub kind: Kind,
    /// Disk space in use, for a directory including everything below it.
    pub allocated_bytes: u64,
    /// Sum of the lengths of all files and symlinks.
    pub apparent_bytes: u64,
    /// Files below, if this is a directory.
    pub file_count: u32,
    /// When the content last changed, in Unix seconds.
    pub modified: i64,
    /// Whether everything below could be read. If not, the sizes are lower limits.
    pub complete: bool,
    /// Whether the file has more than one hard link.
    pub hard_linked: bool,
    /// Whether another name of the same file carries its size. The sizes are zero then.
    pub counted_elsewhere: bool,
    /// Why the scan did not measure this entry, if it did not. The sizes are unknown then, not zero.
    pub boundary: Option<Boundary>,
    /// What is mounted here, if the boundary is a mount point.
    pub mounted: Option<Mounted>,
}

impl Scan {
    /// Describes an entry of the scan.
    pub(crate) fn info(&self, node: NodeRef<'_>) -> EntryInfo {
        EntryInfo {
            name: node.name().to_owned(),
            kind: node.kind(),
            allocated_bytes: node.allocated_bytes(),
            apparent_bytes: node.apparent_bytes(),
            file_count: node.file_count(),
            modified: node.modified(),
            complete: node.is_complete(),
            hard_linked: node.is_hard_linked(),
            counted_elsewhere: node.is_counted_elsewhere(),
            boundary: node.boundary(),
            mounted: self.mounted.get(&node.id()).cloned(),
        }
    }

    /// Summarises the scan, with the `largest` biggest entries directly inside the scanned directory.
    #[must_use]
    pub fn report(&self, largest: usize) -> ScanReport {
        let root = self.tree.root();
        let mut unreadable: Vec<_> = self
            .unreadable
            .iter()
            .map(|(directory, error)| UnreadableDirectory {
                path: self.tree.node(*directory).path(),
                reason: error.to_string(),
            })
            .collect();
        unreadable.sort_unstable_by(|a, b| a.path.cmp(&b.path));

        ScanReport {
            root: root.path(),
            allocated_bytes: root.allocated_bytes(),
            apparent_bytes: root.apparent_bytes(),
            file_count: root.file_count(),
            directory_count: self.tree.directory_count(),
            complete: root.is_complete(),
            unreadable_count: unreadable.len(),
            unreadable,
            excluded_count: self
                .tree
                .nodes()
                .filter(|node| node.boundary() == Some(Boundary::Excluded))
                .count(),
            volume: self.volume_used_bytes.map(|used_bytes| VolumeUsage {
                used_bytes,
                missing_bytes: used_bytes.checked_sub(root.allocated_bytes()),
            }),
            vanished_count: self.vanished_count,
            largest: root
                .largest_children(largest)
                .into_iter()
                .map(|node| self.info(node))
                .collect(),
            elapsed_ms: u64::try_from(self.elapsed.as_millis()).unwrap_or(u64::MAX),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::OsStr;
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::time::Duration;

    use super::*;
    use crate::scan::Entry;
    use crate::tree::{NodeId, TreeBuilder};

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

    fn add(
        builder: &mut TreeBuilder,
        parent: NodeId,
        name: &[u8],
        entry: &Entry,
        boundary: Option<Boundary>,
    ) -> NodeId {
        builder
            .add(parent, OsStr::from_bytes(name), entry, boundary)
            .unwrap()
    }

    #[test]
    fn serializes_to_the_documented_json() {
        let directory = entry(Kind::Directory, 4096, 0);
        let mut builder = TreeBuilder::new(OsStr::from_bytes(b"/data/\xff").into(), &directory);
        let web = add(&mut builder, NodeId::ROOT, b"caf\xe9", &directory, None);
        let file = entry(Kind::File, 8192, 5000);
        add(&mut builder, web, b"data.bin", &file, None);
        let second = add(&mut builder, web, b"z", &directory, None);
        let first = add(&mut builder, web, b"a", &directory, None);
        let mount = add(
            &mut builder,
            NodeId::ROOT,
            b"mnt",
            &directory,
            Some(Boundary::MountPoint),
        );
        builder.mark_unreadable(second);
        builder.mark_unreadable(first);
        let denied = || io::Error::new(io::ErrorKind::PermissionDenied, "permission denied");
        let scan = Scan {
            tree: builder.finish(),
            unreadable: vec![(second, denied()), (first, denied())],
            mounted: HashMap::from([(
                mount,
                Mounted {
                    mount_id: 10,
                    device: "/dev/sdb1".into(),
                    file_system: "ext4".into(),
                },
            )]),
            file_system: Some("ext4".into()),
            volume_used_bytes: Some(30_000),
            vanished_count: 3,
            elapsed: Duration::from_micros(1_234_999),
            left_out: [0; 32],
            inodes: Vec::new(),
        };

        let expected = serde_json::json!({
            "root": "/data/\u{fffd}",
            "allocatedBytes": 24576,
            "apparentBytes": 5000,
            "fileCount": 1,
            "directoryCount": 4,
            "complete": false,
            "unreadableCount": 2,
            "unreadable": [
                { "path": "/data/\u{fffd}/caf\u{fffd}/a", "reason": "permission denied" },
                { "path": "/data/\u{fffd}/caf\u{fffd}/z", "reason": "permission denied" },
            ],
            "excludedCount": 0,
            "volume": { "usedBytes": 30000, "missingBytes": 5424 },
            "vanishedCount": 3,
            "largest": [
                {
                    "name": "caf\u{fffd}",
                    "kind": "directory",
                    "allocatedBytes": 20480,
                    "apparentBytes": 5000,
                    "fileCount": 1,
                    "modified": 0,
                    "complete": false,
                    "hardLinked": false,
                    "countedElsewhere": false,
                    "boundary": null,
                    "mounted": null,
                },
                {
                    "name": "mnt",
                    "kind": "directory",
                    "allocatedBytes": 0,
                    "apparentBytes": 0,
                    "fileCount": 0,
                    "modified": 0,
                    "complete": true,
                    "hardLinked": false,
                    "countedElsewhere": false,
                    "boundary": "mountPoint",
                    "mounted": { "device": "/dev/sdb1", "fileSystem": "ext4" },
                },
            ],
            "elapsedMs": 1234,
        });
        assert_eq!(serde_json::to_value(scan.report(10)).unwrap(), expected);
        assert_eq!(scan.report(1).largest.len(), 1);
    }
}
