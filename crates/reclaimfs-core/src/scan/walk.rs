//! Lists a directory tree with several threads. Only this file knows which library does it.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use dua_core::{Options, Order};

use super::boundary::Boundaries;
use super::{CancelToken, Entry};

/// Entries that are handed over together, so that the threads rarely wait for each other.
const BATCH: usize = 256;

/// Time after which a batch is handed over although it is not full. A slow disk may need seconds to
/// fill one, and the progress would stand still meanwhile.
const BATCH_TIME: Duration = Duration::from_millis(50);

/// Longest wait for entries before the cancel token is checked again.
const CANCEL_CHECK_INTERVAL: Duration = Duration::from_millis(20);

/// One thing the walk came across. A directory always arrives before its contents.
#[derive(Debug)]
pub(super) enum Found {
    /// A name in a directory, or the directory that the walk started at.
    Entry {
        /// Number of this entry, if it is a directory. Numbers count up from 0, the start.
        directory: Option<usize>,
        /// Number of the directory that holds the entry. `None` for the start.
        parent: Option<usize>,
        /// Path of that directory.
        parent_path: Arc<Path>,
        name: OsString,
        /// What `lstat` said.
        entry: io::Result<Entry>,
    },
    /// A directory that could not be listed, or a name in it that could not be read.
    Failed {
        /// The directory or the name. `None` if a thread of the walk died, which ends the walk.
        path: Option<PathBuf>,
        error: io::Error,
    },
}

enum Message {
    Found(Vec<Found>),
    /// Everything was listed.
    End,
}

/// The entries that will be handed over next.
struct Batch {
    entries: Vec<Found>,
    /// When the previous batch was handed over.
    started: Instant,
}

impl Batch {
    fn new(now: Instant) -> Self {
        Self {
            entries: Vec::with_capacity(BATCH),
            started: now,
        }
    }

    /// Adds an entry. Returns all of them when it is time to hand them over.
    fn push(&mut self, found: Found, now: Instant) -> Option<Vec<Found>> {
        self.entries.push(found);
        if self.entries.len() < BATCH && now.duration_since(self.started) < BATCH_TIME {
            return None;
        }
        self.started = now;
        let next = Vec::with_capacity(BATCH);
        Some(std::mem::replace(&mut self.entries, next))
    }
}

/// A running walk.
///
/// The library cannot stop in the middle of a directory, and waits for its threads before it says
/// that it was cancelled. For a directory with a few hundred thousand entries that takes too long.
/// It therefore runs behind a thread of its own, which a cancelled scan leaves to finish by itself.
pub(super) struct Walk {
    messages: Receiver<Message>,
    batch: std::vec::IntoIter<Found>,
    cancel: CancelToken,
}

impl Walk {
    /// Starts to list `root` with `threads` threads. Nothing behind a boundary is listed.
    ///
    /// Fails if the system does not allow another thread.
    pub(super) fn new(
        root: &Path,
        threads: usize,
        boundaries: Arc<Boundaries>,
        cancel: &CancelToken,
    ) -> io::Result<Self> {
        let (sender, messages) = mpsc::sync_channel(4);
        let root = root.to_path_buf();
        let cancelled = cancel.clone();
        let forward = move || {
            let mut walk = list(&root, threads, boundaries);
            let mut batch = Batch::new(Instant::now());
            while let Some(result) = walk.next_cancellable(&cancelled.0) {
                if let Some(entries) = batch.push(found(result), Instant::now())
                    // Nobody listens any more.
                    && sender.send(Message::Found(entries)).is_err()
                {
                    return;
                }
            }
            drop(walk);
            if !cancelled.is_cancelled() && sender.send(Message::Found(batch.entries)).is_ok() {
                sender.send(Message::End).ok();
            }
        };
        thread::Builder::new()
            .name("reclaimfs-walk".to_owned())
            .spawn(forward)?;
        Ok(Self {
            messages,
            batch: Vec::new().into_iter(),
            cancel: cancel.clone(),
        })
    }

    /// The next entry or failure. `None` when everything was listed, or soon after the scan was
    /// cancelled.
    pub(super) fn next(&mut self) -> Option<Found> {
        loop {
            if self.cancel.is_cancelled() {
                return None;
            }
            if let Some(found) = self.batch.next() {
                return Some(found);
            }
            match self.messages.recv_timeout(CANCEL_CHECK_INTERVAL) {
                Ok(Message::Found(batch)) => self.batch = batch.into_iter(),
                Ok(Message::End) => return None,
                Err(RecvTimeoutError::Timeout) => {}
                // A cancelled walk ends without a word, possibly just after the check above.
                Err(RecvTimeoutError::Disconnected) if self.cancel.is_cancelled() => return None,
                // The walk ended without saying so. That must not look like a finished one.
                Err(RecvTimeoutError::Disconnected) => {
                    return Some(Found::Failed {
                        path: None,
                        error: io::Error::other("the walk stopped early"),
                    });
                }
            }
        }
    }
}

fn list(root: &Path, threads: usize, boundaries: Arc<Boundaries>) -> dua_core::Walk {
    let descend = move |found: &dua_core::Entry| {
        // The builder gets the same answer from the same data. Contents of a directory that the
        // builder leaves out would have no place in the tree.
        let Some(Ok(metadata)) = &found.metadata else {
            return false;
        };
        let entry = Entry::from(metadata);
        found.depth == 0
            || boundaries
                .of(&found.parent_path, &found.file_name, &entry)
                .is_none()
    };
    dua_core::walk(
        root,
        threads,
        Order::ParentFirst,
        Options::default(),
        descend,
    )
}

fn found(result: Result<dua_core::Entry, dua_core::Error>) -> Found {
    match result {
        Ok(found) => Found::Entry {
            directory: found.directory_id.map(dua_core::DirectoryId::index),
            parent: found.parent_directory_id.map(dua_core::DirectoryId::index),
            parent_path: found.parent_path,
            name: found.file_name,
            entry: match found.metadata {
                Some(metadata) => metadata.map(|metadata| Entry::from(&metadata)),
                None => Err(io::Error::other("the walk returned no metadata")),
            },
        },
        Err(error) => Found::Failed {
            path: error.path().map(Path::to_path_buf),
            // Without the path, which the report shows next to the reason.
            error: match error.io_error().raw_os_error() {
                Some(code) => io::Error::from_raw_os_error(code),
                None => io::Error::new(error.io_error().kind(), error.io_error().to_string()),
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure() -> Found {
        Found::Failed {
            path: None,
            error: io::Error::other("only a placeholder"),
        }
    }

    #[test]
    fn a_batch_is_handed_over_when_it_is_full_or_old() {
        let start = Instant::now();
        let mut batch = Batch::new(start);
        for _ in 1..BATCH {
            assert!(batch.push(failure(), start).is_none());
        }
        let full = batch.push(failure(), start).unwrap();
        assert_eq!(full.len(), BATCH);

        let soon = start + BATCH_TIME / 2;
        assert!(batch.push(failure(), soon).is_none());
        let late = start + BATCH_TIME;
        assert_eq!(batch.push(failure(), late).unwrap().len(), 2);
        // The time counts from the last batch that was handed over.
        assert!(batch.push(failure(), late + BATCH_TIME / 2).is_none());
    }
}
