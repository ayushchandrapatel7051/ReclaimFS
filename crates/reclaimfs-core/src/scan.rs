//! Measures everything below a directory, without changing anything.

mod boundary;
mod collect;
mod disk;
mod entry;
mod pattern;
mod progress;
mod report;
mod threads;
mod walk;

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::num::NonZeroUsize;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use thiserror::Error;

pub use disk::combine_partitions;
pub use entry::Entry;
pub use pattern::{NamePattern, PatternError};
pub use report::{EntryInfo, ScanReport, UnreadableDirectory, VolumeUsage};

use crate::tree::{Kind, NodeId, ScanTree, TreeFull};
use crate::volumes::{self, Mount, VolumeError};

use boundary::Boundaries;
use collect::Collector;
use progress::Throttle;
use walk::Walk;

/// How to scan.
#[derive(Debug, Clone, Default)]
pub struct ScanOptions {
    /// Files and directories to leave out. They stay in the tree, marked as
    /// [`Excluded`](crate::tree::Boundary::Excluded).
    pub excluded: Vec<PathBuf>,
    /// Names to leave out, wherever they are. The scanned directory itself can have such a name.
    pub excluded_names: Vec<NamePattern>,
    /// Number of threads that read directories. `None` chooses by the type of the disk.
    pub threads: Option<NonZeroUsize>,
}

/// Stops a running scan, analysis or search from another thread. Clones stop the same one.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// Asks it to stop. It returns an error that says so soon afterwards.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether [`Self::cancel`] was called.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Lets a signal handler cancel a scan by setting the flag.
impl From<Arc<AtomicBool>> for CancelToken {
    fn from(flag: Arc<AtomicBool>) -> Self {
        Self(flag)
    }
}

/// How far a running scan is.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// Entries found so far.
    pub entries: u64,
    /// Disk space they use, with every hard-linked file counted once.
    pub allocated_bytes: u64,
    /// The directory that was read last, for display.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub current_directory: PathBuf,
    /// Share of the volume that has been scanned, from 0 to 1. Known only when the scanned directory is
    /// a whole volume whose filesystem reports how many files it holds.
    pub fraction: Option<f64>,
}

/// What is mounted at an entry where the scan stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Mounted {
    /// Kernel id used by the desktop to navigate from a boundary to its own volume.
    #[serde(skip)]
    pub mount_id: u64,
    /// The mount source, for display only: usually a path under `/dev`, or a name such as `proc`.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub device: OsString,
    /// Filesystem type as the kernel names it, for example `ext4`.
    pub file_system: String,
}

/// A finished scan.
#[derive(Debug)]
pub struct Scan {
    /// Every entry and the totals.
    pub tree: ScanTree,
    /// Directories whose contents could not be read completely, and the first reason for each.
    pub unreadable: Vec<(NodeId, io::Error)>,
    /// What is mounted at the entries whose boundary is a mount point.
    pub mounted: HashMap<NodeId, Mounted>,
    /// Type of the filesystem that the scanned directory is on, as the kernel names it.
    pub file_system: Option<String>,
    /// Space that the volume had in use when the scan ended. Known only if the scanned directory is a
    /// whole volume.
    pub volume_used_bytes: Option<u64>,
    /// Entries that disappeared while the scan ran. That is normal on a system in use.
    pub vanished_count: u64,
    /// How long the scan took.
    pub elapsed: Duration,
    /// A hash of what the options left out in the scanned directory. Only scans with the same one can
    /// be compared.
    pub(crate) left_out: [u8; 32],
    /// The inode numbers of the files that a snapshot holds, in the order of the tree.
    pub(crate) inodes: Vec<(NodeId, u64)>,
}

/// The filesystems on which every file has blocks of its own. `fuseblk` is NTFS or exFAT.
const NEVER_SHARE_BLOCKS: [&str; 14] = [
    "exfat", "ext2", "ext3", "ext4", "f2fs", "fuseblk", "hfsplus", "jfs", "msdos", "ntfs", "ntfs3",
    "ramfs", "tmpfs", "vfat",
];

impl Scan {
    /// The inode number of a file, if a snapshot holds it.
    pub(crate) fn inode(&self, file: NodeId) -> Option<u64> {
        let position = self
            .inodes
            .binary_search_by_key(&file, |&(id, _)| id)
            .ok()?;
        Some(self.inodes[position].1)
    }

    /// See [`can_share_blocks`].
    pub(crate) fn can_share_blocks(&self) -> bool {
        if self.tree.is_disk() {
            return self.tree.may_share();
        }
        can_share_blocks(self.file_system.as_deref())
    }
}

/// Whether two files may share the same blocks on a filesystem of this type, or whether it may be
/// unknown. The sizes do not show it then, and most of these can compress files as well.
///
/// Only filesystems that are known not to do this are ruled out. A network or overlay filesystem can have
/// one below it that does.
#[must_use]
pub fn can_share_blocks(file_system: Option<&str>) -> bool {
    !file_system.is_some_and(|name| NEVER_SHARE_BLOCKS.contains(&name))
}

/// Why there is no result.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ScanError {
    /// No readable partition remained.
    #[error("no partition could be measured")]
    NoPartitions,
    /// A disk heading cannot represent another filesystem.
    #[error("a whole-disk scan cannot be used as a partition")]
    NestedDisk,
    /// The directory does not exist or cannot be opened.
    #[error("could not open {}", path.display())]
    Root {
        /// The path as it was passed in.
        path: PathBuf,
        /// What the system reported.
        source: io::Error,
    },
    /// The path leads to something that is not a directory.
    #[error("{} is not a directory", path.display())]
    NotADirectory {
        /// The path as it was passed in.
        path: PathBuf,
    },
    /// The mount points could not be read, so the scan would not know where to stop.
    #[error("could not find out what is mounted")]
    MountTable(#[from] VolumeError),
    /// There are more entries than the scan tree can hold.
    #[error("the directory has too many entries")]
    TooManyEntries,
    /// A thread that reads directories could not start or died, so parts of the tree are missing.
    #[error("the scan stopped because one of its threads failed")]
    Worker(#[source] io::Error),
    /// The scan was cancelled through its [`CancelToken`].
    #[error("the scan was cancelled")]
    Cancelled,
}

impl From<TreeFull> for ScanError {
    fn from(_: TreeFull) -> Self {
        Self::TooManyEntries
    }
}

/// Measures everything below `root`.
///
/// The scan stays on one filesystem, does not follow symlinks and skips mount points. It reports
/// progress on the calling thread: once immediately, then at most ten times per second. Directories
/// that cannot be read do not stop it.
///
/// # Errors
///
/// Returns an error if `root` is not a readable directory, if the mount table cannot be read, or if the
/// scan was cancelled.
pub fn scan(
    root: &Path,
    options: &ScanOptions,
    cancel: &CancelToken,
    mut on_progress: impl FnMut(Progress),
) -> Result<Scan, ScanError> {
    let started = Instant::now();
    let failed = |source| ScanError::Root {
        path: root.to_path_buf(),
        source,
    };
    // The mount table contains no symlinks, so a path that leads through one would never match it.
    let canonical = fs::canonicalize(root).map_err(failed)?;
    let root_entry = Entry::read(&canonical).map_err(failed)?;
    if root_entry.kind != Kind::Directory {
        return Err(ScanError::NotADirectory {
            path: root.to_path_buf(),
        });
    }
    let mounts = volumes::mounts()?;
    let excluded = options
        .excluded
        .iter()
        .map(|path| fs::canonicalize(path).unwrap_or_else(|_| path.clone()));
    let boundaries = Arc::new(Boundaries::new(
        &canonical,
        root_entry.device,
        mounts.iter().map(|mount| {
            let mounted = Mounted {
                mount_id: mount.id,
                device: mount.source.clone(),
                file_system: mount.file_system.clone(),
            };
            (mount.target.clone(), mounted)
        }),
        excluded,
        options.excluded_names.clone(),
    ));
    let threads = options.threads.map_or_else(
        || {
            let source = mount_of(&mounts, &canonical).map(|mount| mount.source.as_os_str());
            threads::choose(root_entry.device, source)
        },
        NonZeroUsize::get,
    );
    let used_inodes = used_inodes(&mounts, &canonical);

    let mut collector = Collector::new(
        canonical.clone(),
        root,
        &root_entry,
        Arc::clone(&boundaries),
    );
    let mut report = |collector: &Collector| {
        on_progress(Progress {
            entries: collector.entries(),
            allocated_bytes: collector.allocated_bytes(),
            current_directory: collector.current_directory().to_path_buf(),
            fraction: progress::fraction(collector.entries(), used_inodes),
        });
    };
    if cancel.is_cancelled() {
        return Err(ScanError::Cancelled);
    }
    report(&collector);
    let mut throttle = Throttle::new(Instant::now());
    let mut walk = Walk::new(&canonical, threads, boundaries, cancel).map_err(ScanError::Worker)?;
    while let Some(found) = walk.next() {
        collector.add(found)?;
        if throttle.is_due(Instant::now) {
            report(&collector);
        }
    }
    // The walk also ends when it is cancelled, and then the tree has only a part of the entries.
    if cancel.is_cancelled() {
        return Err(ScanError::Cancelled);
    }
    let mut scan = collector.finish(started)?;
    scan.file_system = mount_of(&mounts, &canonical).map(|mount| mount.file_system.clone());
    scan.volume_used_bytes = volume_used_bytes(&mounts, &canonical);
    Ok(scan)
}

/// How many threads read what is in this directory. If its disk is unknown, it counts as an SSD.
pub(crate) fn threads_for(directory: &Path) -> usize {
    let device = fs::metadata(directory).map_or(0, |metadata| metadata.dev());
    let mounts = volumes::mounts().unwrap_or_default();
    let source = mount_of(&mounts, directory).map(|mount| mount.source.as_os_str());
    threads::choose(device, source)
}

/// The mount that `path` is on: the deepest mount point above it, and of several mounts there the
/// last one, which covers the others.
fn mount_of<'a>(mounts: &'a [Mount], path: &Path) -> Option<&'a Mount> {
    mounts
        .iter()
        .filter(|mount| path.starts_with(&mount.target))
        .max_by_key(|mount| mount.target.as_os_str().len())
}

/// Whether `path` is where a whole filesystem is mounted, not a part of one as with a bind mount or
/// a subvolume. Only then do the figures of the filesystem describe what a scan of `path` covers.
fn is_whole_filesystem(mounts: &[Mount], path: &Path) -> bool {
    mount_of(mounts, path).is_some_and(|mount| mount.target == path && mount.root == "/")
}

/// The space in use on the volume, if `path` is a whole one.
fn volume_used_bytes(mounts: &[Mount], path: &Path) -> Option<u64> {
    if !is_whole_filesystem(mounts, path) {
        return None;
    }
    let capacity = volumes::capacity_at(path).ok()?;
    Some(capacity.used_bytes)
}

/// How many inodes the scan can expect to find. Known only if `path` is a whole volume.
fn used_inodes(mounts: &[Mount], path: &Path) -> Option<u64> {
    if !is_whole_filesystem(mounts, path) {
        return None;
    }
    let stat = rustix::fs::statvfs(path).ok()?;
    progress::used_inodes(stat.f_files, stat.f_ffree)
}

#[cfg(test)]
mod tests;
