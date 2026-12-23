//! What is different between two snapshots, and which directories explain it.

mod explain;
#[cfg(test)]
mod tests;
mod tree;

use std::path::PathBuf;

use serde::Serialize;

pub(super) use self::tree::{Tree, When};
use super::{Difference, Snapshot, SnapshotError, SnapshotId, logs};
use crate::store::{Store, Stored};
use crate::tree::Kind;

/// The most files in each list. How many there are is said next to it.
const MAX_FILES: usize = 100;

/// What has changed from one snapshot to a later one.
///
/// A snapshot leaves out small things, so where something is missing on one side, its size there was
/// anything from zero up to just under [`DIRECTORY_BYTES`](super::DIRECTORY_BYTES) or
/// [`FILE_BYTES`](super::FILE_BYTES). The sizes of the directories around it are exact. Of all the
/// sizes that fit both, the ones with the least change are taken. So:
///
/// - [`Self::grown_bytes`] minus [`Self::shrunk_bytes`] is exactly the difference of the two totals.
/// - Neither is more than what really grew or shrunk. A change that the records cannot show, such as
///   one file growing while its small neighbour shrinks, is missing from both.
/// - The same holds for the change inside a directory that both snapshots have. Of an entry that only
///   one has, the row can be off by less than the limit above.
///
/// Sizes are only as good as the scans: see [`Growth::exact`].
///
/// A moved file is neither growth nor loss, because it takes no more space than before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    /// The earlier snapshot.
    pub before: Snapshot,
    /// The later one.
    pub after: Snapshot,
    /// All growth together. Without what has shrunk, which is counted apart, so that a loss in one
    /// place does not hide a growth in another.
    pub grown_bytes: u64,
    /// Everything that has shrunk, together.
    pub shrunk_bytes: u64,
    /// Where the growth was, most first. No byte is counted in two of these.
    pub grown: Vec<Growth>,
    /// The same for what has shrunk. The bytes say by how much.
    pub shrunk: Vec<Growth>,
    /// Files that are large now, and were not there or small before. Without those that were moved.
    pub new_files: FileChanges,
    /// Files that were large before, and are not there now or small. Without those that were moved.
    pub deleted_files: FileChanges,
    /// Large files that have another path now, largest first.
    pub moved_files: Vec<MovedFile>,
    /// How many were moved, also those that are not listed.
    pub moved_count: usize,
    /// Log files that have grown, those that grow the fastest first.
    pub growing_logs: Vec<LogGrowth>,
}

/// A directory or a file that explains a part of the change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Growth {
    /// For display only.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub path: PathBuf,
    /// A directory or a file.
    pub kind: Kind,
    /// By how much it has grown or shrunk. Without what other rows explain, if [`Self::is_rest`].
    pub bytes: u64,
    /// How large it was. `None` if it was not there or too small to be recorded.
    pub before_bytes: Option<u64>,
    /// How large it is now, in the same way.
    pub after_bytes: Option<u64>,
    /// Whether something in this directory has a row of its own. Then this row is about the rest.
    pub is_rest: bool,
    /// Whether everything in it could be read both times. If not, the change may only seem to be one.
    pub exact: bool,
}

/// Files that appeared or disappeared.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FileChanges {
    /// How many there are, also those that are not listed.
    pub count: usize,
    /// Disk space of all of them.
    pub allocated_bytes: u64,
    /// The largest ones, largest first.
    pub files: Vec<FileChange>,
}

/// One of the [`FileChanges`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    /// For display only.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub path: PathBuf,
    /// Disk space in use, in the snapshot that has the file.
    pub allocated_bytes: u64,
    /// When the content last changed, in Unix seconds.
    pub modified: i64,
}

/// A file with another path than before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MovedFile {
    /// Where it was, for display only.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub from: PathBuf,
    /// Where it is now, for display only.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub to: PathBuf,
    /// Disk space in use.
    pub allocated_bytes: u64,
}

/// A log file that has grown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LogGrowth {
    /// For display only.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub path: PathBuf,
    /// How large it was. `None` if it was not there or too small to be recorded.
    pub before_bytes: Option<u64>,
    /// How large it is now.
    pub after_bytes: u64,
    /// How much it has grown per day, on average. At least this much if the earlier size is `None`.
    pub bytes_per_day: u64,
}

/// Compares two snapshots of a series. It does not matter which one is named first: the result always
/// goes from the older to the newer one.
///
/// # Errors
///
/// Returns an error if one of them does not exist, if they are not of the same series, or if the
/// database cannot be read.
pub fn compare(store: &Store, a: SnapshotId, b: SnapshotId) -> Result<Comparison, SnapshotError> {
    let load = |id| {
        let (snapshot, key, records) = store
            .snapshot_with_records(id)?
            .ok_or(SnapshotError::Unknown(id))?;
        Ok::<_, SnapshotError>((snapshot, key, records))
    };
    let (mut before, mut after) = (load(a)?, load(b)?);
    let differences = [
        (before.1.root != after.1.root, Difference::Root),
        (before.1.volume != after.1.volume, Difference::Volume),
        (before.1.left_out != after.1.left_out, Difference::LeftOut),
    ];
    if let Some(&(_, difference)) = differences.iter().find(|(differs, _)| *differs) {
        return Err(SnapshotError::NotComparable(a, b, difference));
    }
    if (before.0.taken_at, before.0.id) > (after.0.taken_at, after.0.id) {
        std::mem::swap(&mut before, &mut after);
    }
    Ok(describe(before.0, after.0, before.2, after.2))
}

fn describe(
    before: Snapshot,
    after: Snapshot,
    records_before: Vec<Stored>,
    records_after: Vec<Stored>,
) -> Comparison {
    let tree = Tree::new(records_before, records_after);
    let changes = tree.changes();
    let growing_logs = logs::growing(&tree, after.taken_at.abs_diff(before.taken_at));
    let moved_files = largest(
        tree.moves
            .iter()
            .map(|&(from, to)| {
                (
                    tree.recorded(to, When::After).unwrap_or_default(),
                    (from, to),
                )
            })
            .collect(),
        MAX_FILES,
        |&(from, to)| (tree.path(to), tree.path(from)),
    );
    Comparison {
        before,
        after,
        grown_bytes: changes.grown.first().copied().unwrap_or_default(),
        shrunk_bytes: changes.shrunk.first().copied().unwrap_or_default(),
        grown: explain::explain(&tree, &changes.grown),
        shrunk: explain::explain(&tree, &changes.shrunk),
        new_files: only_in(&tree, When::After),
        deleted_files: only_in(&tree, When::Before),
        moved_count: tree.moves.len(),
        moved_files: moved_files
            .into_iter()
            .map(|(allocated_bytes, (to, from), _)| MovedFile {
                from,
                to,
                allocated_bytes,
            })
            .collect(),
        growing_logs,
    }
}

/// The files that only one side has, without those that were moved.
fn only_in(tree: &Tree, when: When) -> FileChanges {
    let files: Vec<_> = tree
        .files_only_in(when)
        .map(|(at, bytes, modified)| (bytes, (at, modified)))
        .collect();
    let count = files.len();
    let allocated_bytes = files.iter().map(|&(bytes, _)| bytes).sum();
    let files = largest(files, MAX_FILES, |&(at, _)| tree.path(at))
        .into_iter()
        .map(|(allocated_bytes, path, (_, modified))| FileChange {
            path,
            allocated_bytes,
            modified,
        })
        .collect();
    FileChanges {
        count,
        allocated_bytes,
        files,
    }
}

/// The items with the largest sizes, largest first, and those of one size by their key. The key is
/// built only for items that can be among them, because a path is costly.
pub(super) fn largest<Item, Key: Ord>(
    mut items: Vec<(u64, Item)>,
    count: usize,
    key: impl Fn(&Item) -> Key,
) -> Vec<(u64, Key, Item)> {
    items.sort_by_key(|&(size, _)| std::cmp::Reverse(size));
    if let Some(&(least, _)) = items.get(count.saturating_sub(1)) {
        items.retain(|&(size, _)| size >= least);
    }
    let mut keyed: Vec<_> = items
        .into_iter()
        .map(|(size, item)| (size, key(&item), item))
        .collect();
    keyed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    keyed.truncate(count);
    keyed
}
