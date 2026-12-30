//! Finds files with the same content.
//!
//! A search reads as little as possible. Names of one file are not copies of each other, a file whose
//! length occurs only once is never opened, and the first and last blocks are compared before a file is
//! read completely. What was read is remembered in the [`Store`], so the next search reads only what is
//! new.

mod candidates;
mod content;
mod extents;
mod lookup;
mod pool;
mod report;
mod savings;
mod search;

use std::io;
use std::num::NonZeroUsize;
use std::time::{Duration, Instant};

use serde::Serialize;
use thiserror::Error;

pub use report::{DuplicateFile, DuplicateGroup, DuplicateReport, Listed, Protection};

use crate::scan::{CancelToken, Scan};
use crate::store::{Store, StoreError};
use crate::tree::NodeId;
use crate::volumes;

use extents::Blocks;

/// The shortest time between two reports of progress within a step.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// The smallest limit for the length of files. Shorter ones take long to read for the little space that
/// they use.
pub const SMALLEST_LIMIT: u64 = 64 * 1024;

/// The limit that suits most searches.
pub const USUAL_LIMIT: u64 = 1024 * 1024;

/// How to search.
#[derive(Debug, Clone)]
pub struct SearchOptions {
    /// Files that are shorter than this are left out. Less than [`SMALLEST_LIMIT`] counts as that.
    pub min_bytes: u64,
    /// Number of threads that read files. `None` chooses by the type of the disk.
    pub threads: Option<NonZeroUsize>,
    /// The present, in Unix seconds.
    pub now: i64,
}

/// How far a running search is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SearchProgress {
    /// What it is doing. The figures are about this step and start again with the next one.
    pub step: SearchStep,
    /// Files that are done.
    pub done_files: u64,
    /// All files of this step.
    pub total_files: u64,
    /// Length of the files that are done, and of what has been read of the others.
    pub done_bytes: u64,
    /// Length of all files of this step.
    pub total_bytes: u64,
}

/// The steps of a search, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SearchStep {
    /// Compares the first and last blocks of the files that have the same length as another one.
    Comparing,
    /// Reads the files completely that could still be copies of each other. This takes the longest.
    Reading,
}

/// Why a search has no result.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum SearchError {
    /// It was cancelled through its [`CancelToken`]. What had been read by then is remembered.
    #[error("the search was cancelled")]
    Cancelled,
    /// A thread that reads files could not start or died, so copies would be missing.
    #[error("the search stopped because one of its threads failed")]
    Worker(#[source] io::Error),
}

/// What a search found in a scan. [`Self::report`] describes it.
#[derive(Debug)]
pub struct Duplicates {
    groups: Vec<Group>,
    min_bytes: u64,
    left_out_bytes: u64,
    unreadable_count: u64,
    changed_count: u64,
    read_bytes: u64,
    elapsed: Duration,
    /// Why what was read is not remembered.
    store_problem: Option<StoreError>,
}

/// Files with the same content.
#[derive(Debug)]
struct Group {
    /// Length of each of them.
    length: u64,
    /// At least two, sorted by path.
    copies: Vec<OneCopy>,
}

/// One of the files of a [`Group`].
#[derive(Debug)]
struct OneCopy {
    /// The name that carries its size in the scan.
    file: NodeId,
    /// Its other names in the scan, sorted by path.
    other_names: Vec<NodeId>,
    blocks: Blocks,
}

/// Looks for files of the scan that have the same content, and reads files for that.
///
/// `managed` are the folders whose files belong to a program, see
/// [`Analysis::managed`](crate::detect::Analysis::managed). They are left out, because a program relies on
/// every one of its copies. Without a `store`, a search has to read again what an earlier one has read.
///
/// It reports progress on the calling thread: once at the start of each step, then at most ten times per
/// second. Files that cannot be read do not stop it. It changes nothing but the store.
///
/// # Errors
///
/// Returns an error if it was cancelled, or if a thread failed.
pub fn find(
    scan: &Scan,
    managed: &[NodeId],
    options: &SearchOptions,
    store: Option<&mut Store>,
    cancel: &CancelToken,
    on_progress: impl FnMut(SearchProgress),
) -> Result<Duplicates, SearchError> {
    let options = SearchOptions {
        min_bytes: options.min_bytes.max(SMALLEST_LIMIT),
        ..options.clone()
    };
    // Without a key, the files could not be told from those of another filesystem.
    // A single volume cache cannot safely index inodes from multiple devices.
    let store = store
        .filter(|_| !scan.tree.is_disk())
        .and_then(|store| Some((store, volumes::key(&scan.tree.root().path())?)));
    find_from(
        scan,
        managed,
        &options,
        store,
        cancel,
        PROGRESS_INTERVAL,
        on_progress,
    )
}

/// The same without the smallest limit, so that tests can do with short files.
fn find_from<M: search::Memory>(
    scan: &Scan,
    managed: &[NodeId],
    options: &SearchOptions,
    store: Option<(&mut M, String)>,
    cancel: &CancelToken,
    interval: Duration,
    on_progress: impl FnMut(SearchProgress),
) -> Result<Duplicates, SearchError> {
    let started = Instant::now();
    let candidates = candidates::collect(scan, managed, options.min_bytes);
    let found = search::run(
        scan,
        candidates.files,
        options,
        store,
        cancel,
        interval,
        on_progress,
    )?;
    Ok(Duplicates {
        groups: found.groups,
        min_bytes: options.min_bytes,
        left_out_bytes: candidates.left_out_bytes,
        unreadable_count: found.unreadable_count,
        changed_count: found.changed_count,
        read_bytes: found.read_bytes,
        elapsed: started.elapsed(),
        store_problem: found.store_problem,
    })
}

#[cfg(test)]
mod tests;
