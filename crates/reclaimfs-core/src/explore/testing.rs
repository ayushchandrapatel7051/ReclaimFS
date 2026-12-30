//! Scans that tests build by hand.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use crate::scan::{Entry, Mounted, Scan};
use crate::snapshots::{self, Since, SnapshotId};
use crate::store::Store;
use crate::tree::{Boundary, Kind, NodeId, TreeBuilder};

/// Builds a scan of `/data`, one entry at a time. No entry takes more space than it is given.
pub(crate) struct Fixture {
    builder: TreeBuilder,
    mounted: HashMap<NodeId, Mounted>,
}

/// An entry that uses `bytes` of disk space.
pub(crate) fn entry(kind: Kind, bytes: u64) -> Entry {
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
    pub(crate) fn new() -> Self {
        Self {
            builder: TreeBuilder::new("/data".into(), &entry(Kind::Directory, 0)),
            mounted: HashMap::new(),
        }
    }

    pub(crate) fn directory(&mut self, parent: NodeId, name: &str) -> NodeId {
        self.add(parent, OsStr::new(name), &entry(Kind::Directory, 0))
    }

    pub(crate) fn file(&mut self, parent: NodeId, name: &str, bytes: u64) -> NodeId {
        self.add(parent, OsStr::new(name), &entry(Kind::File, bytes))
    }

    pub(crate) fn add(&mut self, parent: NodeId, name: &OsStr, entry: &Entry) -> NodeId {
        self.builder.add(parent, name, entry, None).unwrap()
    }

    pub(crate) fn mount_point(&mut self, parent: NodeId, name: &str) -> NodeId {
        let entry = entry(Kind::Directory, 0);
        let boundary = Some(Boundary::MountPoint);
        let id = self
            .builder
            .add(parent, OsStr::new(name), &entry, boundary)
            .unwrap();
        let mounted = Mounted {
            mount_id: 10,
            device: "/dev/sdb1".into(),
            file_system: "ext4".into(),
        };
        self.mounted.insert(id, mounted);
        id
    }

    pub(crate) fn excluded_file(&mut self, parent: NodeId, name: &str) -> NodeId {
        let entry = entry(Kind::File, 1);
        let boundary = Some(Boundary::Excluded);
        self.builder
            .add(parent, OsStr::new(name), &entry, boundary)
            .unwrap()
    }

    pub(crate) fn mark_unreadable(&mut self, directory: NodeId) {
        self.builder.mark_unreadable(directory);
    }

    pub(crate) fn finish(self) -> Scan {
        Scan {
            tree: self.builder.finish(),
            unreadable: Vec::new(),
            mounted: self.mounted,
            file_system: None,
            volume_used_bytes: None,
            vanished_count: 0,
            elapsed: Duration::ZERO,
            left_out: [0; 32],
            inodes: Vec::new(),
        }
    }
}

/// A database of its own that holds one snapshot. It is removed when this is dropped.
pub(crate) struct Saved {
    directory: PathBuf,
    pub(crate) store: Store,
    pub(crate) snapshot: SnapshotId,
}

impl Saved {
    pub(crate) fn new(scan: &Scan) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("reclaimfs-since-{}-{number}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        let mut store = Store::open(&directory.join("reclaimfs.db")).unwrap();
        let snapshot = snapshots::save(&mut store, scan, 0).unwrap();
        Self {
            directory,
            store,
            snapshot,
        }
    }
}

impl Drop for Saved {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the directory of this test"
    )]
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

/// `before` as a snapshot, next to `after`.
pub(crate) fn since(before: &Scan, after: &Scan) -> Since {
    let saved = Saved::new(before);
    Since::new(&saved.store, saved.snapshot, after).unwrap()
}
