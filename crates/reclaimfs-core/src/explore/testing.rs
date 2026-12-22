//! Scans that tests build by hand.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::time::Duration;

use crate::scan::{Entry, Mounted, Scan};
use crate::tree::{Boundary, Kind, NodeId, TreeBuilder};

/// Builds a scan of `/data`, one entry at a time. No entry takes more space than it is given.
pub(super) struct Fixture {
    builder: TreeBuilder,
    mounted: HashMap<NodeId, Mounted>,
}

/// An entry that uses `bytes` of disk space.
pub(super) fn entry(kind: Kind, bytes: u64) -> Entry {
    Entry {
        kind,
        allocated_bytes: bytes,
        apparent_bytes: bytes,
        modified: 0,
        device: 1,
        inode: 0,
        links: 1,
        owned: true,
    }
}

impl Fixture {
    pub(super) fn new() -> Self {
        Self {
            builder: TreeBuilder::new("/data".into(), &entry(Kind::Directory, 0)),
            mounted: HashMap::new(),
        }
    }

    pub(super) fn directory(&mut self, parent: NodeId, name: &str) -> NodeId {
        self.add(parent, OsStr::new(name), &entry(Kind::Directory, 0))
    }

    pub(super) fn file(&mut self, parent: NodeId, name: &str, bytes: u64) -> NodeId {
        self.add(parent, OsStr::new(name), &entry(Kind::File, bytes))
    }

    pub(super) fn add(&mut self, parent: NodeId, name: &OsStr, entry: &Entry) -> NodeId {
        self.builder.add(parent, name, entry, None).unwrap()
    }

    pub(super) fn mount_point(&mut self, parent: NodeId, name: &str) -> NodeId {
        let entry = entry(Kind::Directory, 0);
        let boundary = Some(Boundary::MountPoint);
        let id = self
            .builder
            .add(parent, OsStr::new(name), &entry, boundary)
            .unwrap();
        let mounted = Mounted {
            device: "/dev/sdb1".into(),
            file_system: "ext4".into(),
        };
        self.mounted.insert(id, mounted);
        id
    }

    pub(super) fn excluded_file(&mut self, parent: NodeId, name: &str) -> NodeId {
        let entry = entry(Kind::File, 1);
        let boundary = Some(Boundary::Excluded);
        self.builder
            .add(parent, OsStr::new(name), &entry, boundary)
            .unwrap()
    }

    pub(super) fn mark_unreadable(&mut self, directory: NodeId) {
        self.builder.mark_unreadable(directory);
    }

    pub(super) fn finish(self) -> Scan {
        Scan {
            tree: self.builder.finish(),
            unreadable: Vec::new(),
            mounted: self.mounted,
            file_system: None,
            volume_used_bytes: None,
            vanished_count: 0,
            elapsed: Duration::ZERO,
        }
    }
}
