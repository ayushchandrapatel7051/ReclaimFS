//! Join disjoint, already measured filesystems without walking their contents again.

use super::{CancelToken, Scan, ScanError, volumes};
use crate::tree::{NodeId, ScanTree};
use std::os::unix::ffi::OsStrExt;
use std::time::Duration;

/// Create a single analysis result from the measured partitions of a disk, in
/// mount path order. Returns their root ids in the same order. The caller verifies
/// that each filesystem is represented once and that the mounts have not changed.
///
/// # Errors
/// Returns an error if there are no partitions, a partition is itself a disk
/// result, the combined tree exceeds the index limit, or cancellation was requested.
pub fn combine_partitions(
    disk: &str,
    partitions: Vec<Scan>,
    complete: bool,
    cancel: &CancelToken,
) -> Result<(Scan, Vec<NodeId>), ScanError> {
    if partitions.is_empty() {
        return Err(ScanError::NoPartitions);
    }
    let mut combined = Scan {
        tree: ScanTree::disk(format!("Entire disk · {disk}").into(), complete),
        unreadable: Vec::new(),
        mounted: std::collections::HashMap::new(),
        file_system: None,
        volume_used_bytes: None,
        vanished_count: 0,
        elapsed: Duration::ZERO,
        left_out: [0; 32],
        inodes: Vec::new(),
    };
    let count = partitions.len() as u64;
    let mut roots = Vec::with_capacity(partitions.len());
    let mut scope = blake3::Hasher::new();
    for (index, part) in (0_u64..).zip(partitions) {
        if cancel.is_cancelled() {
            return Err(ScanError::Cancelled);
        }
        if part.tree.is_disk() {
            return Err(ScanError::NestedDisk);
        }
        let path = part.tree.root().path();
        let volume = volumes::key(&path)
            .unwrap_or_else(|| format!("device:{}", part.tree.device(NodeId::ROOT)));
        // Only compare snapshots of the same mounted filesystems and exclusions.
        scope.update(path.as_os_str().as_bytes()).update(&[0]);
        scope
            .update(volume.as_bytes())
            .update(&[0])
            .update(&part.left_out);
        let sharing = part.can_share_blocks();
        let base = combined.tree.append_partition(part.tree, sharing)?;
        roots.push(base);
        combined.unreadable.extend(
            part.unreadable
                .into_iter()
                .map(|(id, reason)| (id.shifted(base), reason)),
        );
        combined.mounted.extend(
            part.mounted
                .into_iter()
                .map(|(id, mount)| (id.shifted(base), mount)),
        );
        // Snapshot move detection uses a single integer. Reserve a distinct
        // remainder for each partition. Overflow means unknown identity.
        combined
            .inodes
            .extend(part.inodes.into_iter().map(|(id, inode)| {
                let identity = inode
                    .checked_mul(count)
                    .filter(|n| *n != 0)
                    .and_then(|n| n.checked_add(index))
                    .unwrap_or_default();
                (id.shifted(base), identity)
            }));
        combined.vanished_count += part.vanished_count;
        combined.elapsed += part.elapsed;
    }
    combined.left_out = *scope.finalize().as_bytes();
    Ok((combined, roots))
}
