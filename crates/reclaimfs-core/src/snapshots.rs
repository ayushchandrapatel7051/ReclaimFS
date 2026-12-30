//! What earlier scans found, to see later what has grown.
//!
//! A snapshot holds the totals of a scan, every directory from [`DIRECTORY_BYTES`] on and every file
//! from [`FILE_BYTES`] on. Everything smaller is contained in the size of its directory. So where
//! something is missing from a snapshot, it was not there or it was small, and nobody can tell which.
//!
//! Two snapshots can be compared if they are of the same series: of the same folder on the same
//! filesystem, with the same things left out.

mod compare;
mod logs;
mod since;

use std::fmt;
use std::num::ParseIntError;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use compare::{Comparison, FileChange, FileChanges, Growth, LogGrowth, MovedFile, compare};
pub use since::{Change, Since};

use crate::scan::Scan;
use crate::store::{Store, StoreError};
use crate::tree::{Kind, NodeId, NodeRef};
use crate::volumes::{self, Capacity};

/// The smallest directory that a snapshot holds, by the disk space in use.
pub const DIRECTORY_BYTES: u64 = 1024 * 1024;

/// The smallest file that a snapshot holds, by the disk space in use.
pub const FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Identifies a snapshot in the database. People type it, so it is short, and it is never given to
/// another snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
pub struct SnapshotId(pub(crate) i64);

impl fmt::Display for SnapshotId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl FromStr for SnapshotId {
    type Err = ParseIntError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Self)
    }
}

/// An earlier scan and its totals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Identifies it in the database.
    pub id: SnapshotId,
    /// The scanned directory.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub root: PathBuf,
    /// When the scan ended, in Unix seconds.
    pub taken_at: i64,
    /// Disk space in use.
    pub allocated_bytes: u64,
    /// Everything that is not a directory.
    pub file_count: u32,
    /// Directories, including the scanned one.
    pub directory_count: u32,
    /// How many directories could not be read completely. If there are any, the sizes are lower limits.
    pub unreadable_count: u32,
    /// How full the filesystem was that holds the directory, if it said so.
    pub volume: Option<Capacity>,
    /// Whether it stays until somebody removes it. The others are thinned out as they get older.
    pub pinned: bool,
}

/// Why snapshots cannot be used.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum SnapshotError {
    /// The database cannot be used.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// It was removed, or there never was one.
    #[error("there is no earlier scan {0}")]
    Unknown(SnapshotId),
    /// The snapshots are not of the same series.
    #[error("scans {0} and {1} cannot be compared: {2}")]
    NotComparable(SnapshotId, SnapshotId, Difference),
    /// The snapshot is not of the same series as the scan.
    #[error("scan {0} cannot be compared with this one")]
    OtherSeries(SnapshotId),
}

/// What two snapshots do not have in common.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Difference {
    /// They are of different directories.
    #[error("they are of different folders")]
    Root,
    /// They are of the same path on different filesystems.
    #[error("another disk was mounted there")]
    Volume,
    /// The settings left out other things.
    #[error("the settings left out other files and folders")]
    LeftOut,
}

/// What the scans of a series have in common.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SeriesKey {
    /// Tells the filesystem from others.
    pub(crate) volume: String,
    pub(crate) root: PathBuf,
    /// A hash of what was left out.
    pub(crate) left_out: [u8; 32],
}

impl SeriesKey {
    pub(crate) fn of(scan: &Scan) -> Self {
        let root = scan.tree.root().path();
        // Without a lasting key, the type of the filesystem has to do. It says less, but here a mix-up
        // leads to a strange comparison at worst.
        let volume = if scan.tree.is_disk() {
            // The combined scope includes all partition identities. The label is not a path.
            String::from("disk")
        } else {
            volumes::key(&root).unwrap_or_else(|| {
                let file_system = scan.file_system.as_deref().unwrap_or("unknown");
                format!("type:{file_system}")
            })
        };
        Self {
            volume,
            root,
            left_out: scan.left_out,
        }
    }
}

/// A directory or file as a snapshot holds it. `parent` says where the directory around it is, and
/// what that means depends on where the entry comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Record<Parent, Name> {
    /// `None` for the scanned directory.
    pub(crate) parent: Option<Parent>,
    /// Of the scanned directory the whole path.
    pub(crate) name: Name,
    pub(crate) allocated_bytes: u64,
    pub(crate) details: Details,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Details {
    Directory { file_count: u32, complete: bool },
    File { modified: i64, inode: u64 },
}

/// Saves what a scan found, and thins out older snapshots. `now` is the present, in Unix seconds.
///
/// # Errors
///
/// Returns an error if the database cannot be written to. Then nothing has changed.
pub fn save(store: &mut Store, scan: &Scan, now: i64) -> Result<SnapshotId, StoreError> {
    let root = scan.tree.root();
    let totals = Snapshot {
        // Given by the database.
        id: SnapshotId(0),
        root: root.path(),
        taken_at: now,
        allocated_bytes: root.allocated_bytes(),
        file_count: root.file_count(),
        directory_count: scan.tree.directory_count(),
        unreadable_count: u32::try_from(scan.unreadable.len()).unwrap_or(u32::MAX),
        volume: if scan.tree.is_disk() {
            None
        } else {
            volumes::capacity_at(&root.path()).ok()
        },
        pinned: false,
    };
    store.save_snapshot(&SeriesKey::of(scan), &totals, records(scan))
}

/// What a snapshot holds of a scan. A directory comes before what is in it, and the scanned one first.
/// Each comes with its own id, and with that of its directory as the parent.
fn records(scan: &Scan) -> impl Iterator<Item = (NodeId, Record<NodeId, &std::ffi::OsStr>)> {
    let is_recorded = |node: &NodeRef<'_>| match node.kind() {
        _ if node.id() == NodeId::ROOT => true,
        _ if node.boundary().is_some() || node.is_counted_elsewhere() => false,
        Kind::Directory => node.allocated_bytes() >= DIRECTORY_BYTES,
        Kind::File => node.allocated_bytes() >= FILE_BYTES,
        Kind::Symlink | Kind::Other => false,
    };
    scan.tree.nodes().filter(is_recorded).map(|node| {
        let details = if node.kind() == Kind::Directory {
            Details::Directory {
                file_count: node.file_count(),
                complete: node.is_complete(),
            }
        } else {
            Details::File {
                modified: node.modified(),
                inode: scan.inode(node.id()).unwrap_or_default(),
            }
        };
        let record = Record {
            parent: node.parent().map(NodeRef::id),
            name: node.name(),
            allocated_bytes: node.allocated_bytes(),
            details,
        };
        (node.id(), record)
    })
}

/// All snapshots, or only those of one directory, newest first.
///
/// # Errors
///
/// Returns an error if the database cannot be read.
pub fn list(store: &Store, root: Option<&Path>) -> Result<Vec<Snapshot>, StoreError> {
    store.snapshots(root)
}

/// The snapshots that this scan can be compared with, newest first. If the scan was saved, its own is
/// among them.
///
/// # Errors
///
/// Returns an error if the database cannot be read.
pub fn of_scan(store: &Store, scan: &Scan) -> Result<Vec<Snapshot>, StoreError> {
    store.snapshots_of_series(&SeriesKey::of(scan))
}

/// The snapshots that this one can be compared with, newest first, with itself among them.
///
/// # Errors
///
/// Returns an error if there is no such snapshot or if the database cannot be read.
pub fn series(store: &Store, snapshot: SnapshotId) -> Result<Vec<Snapshot>, SnapshotError> {
    let (_, key) = store
        .snapshot(snapshot)?
        .ok_or(SnapshotError::Unknown(snapshot))?;
    Ok(store.snapshots_of_series(&key)?)
}

/// The newest snapshot of every directory that was scanned, newest first.
///
/// # Errors
///
/// Returns an error if the database cannot be read.
pub fn newest_of_each(store: &Store) -> Result<Vec<Snapshot>, StoreError> {
    let mut newest: Vec<Snapshot> = Vec::new();
    for snapshot in store.snapshots(None)? {
        if !newest.iter().any(|known| known.root == snapshot.root) {
            newest.push(snapshot);
        }
    }
    Ok(newest)
}

/// Keeps a snapshot until somebody removes it, or lets it be thinned out again.
///
/// # Errors
///
/// Returns an error if there is no such snapshot or if the database cannot be written to.
pub fn set_pinned(
    store: &mut Store,
    snapshot: SnapshotId,
    pinned: bool,
) -> Result<(), SnapshotError> {
    if store.set_pinned(snapshot, pinned)? {
        Ok(())
    } else {
        Err(SnapshotError::Unknown(snapshot))
    }
}

/// Forgets what a scan found. The files that it saw are not touched.
///
/// # Errors
///
/// Returns an error if there is no such snapshot or if the database cannot be written to.
pub fn remove(store: &mut Store, snapshot: SnapshotId) -> Result<(), SnapshotError> {
    if store.remove_snapshot(snapshot)? {
        Ok(())
    } else {
        Err(SnapshotError::Unknown(snapshot))
    }
}
