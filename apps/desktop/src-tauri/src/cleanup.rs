//! The preview that waits for an approval, and the cleanup that is running.
//!
//! Nothing here decides what is safe, and nothing here touches a file: `reclaimfs-cleanup` does both.

use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use reclaimfs_cleanup::{Cleaner, CleanupHistory, CleanupPreview, Preview, RunProgress, RunReport};
use reclaimfs_core::plan::Choice;
use reclaimfs_core::scan::CancelToken;
use reclaimfs_core::store::journal::ItemId;
use serde::Serialize;

use crate::error::{CommandError, ErrorCode, describe};
use crate::scans::{ScanEvent, Scans};

/// What a cleanup tells the UI: any number of `Progress`, then exactly one of the others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum CleanupEvent {
    Progress(RunProgress),
    /// It ended, also if it was cancelled or an item failed. The report says so.
    Finished {
        report: RunReport,
    },
    /// Nothing was touched.
    Failed {
        error: CommandError,
    },
}

/// The application state of the cleanup. Clones share it.
#[derive(Debug, Clone)]
pub(crate) struct Cleanups {
    /// Why there is none, as text.
    cleaner: Result<Cleaner, String>,
    state: Arc<Mutex<State>>,
    /// Told when a run has ended.
    idle: Arc<Condvar>,
}

#[derive(Debug, Default)]
struct State {
    /// The only preview that can be approved, and the scan that it was made from.
    pending: Option<(Preview, Option<u64>)>,
    /// Stops the preview that was asked for last. Only that one may become `pending`.
    newest: CancelToken,
    /// Stops the run that is under way.
    running: Option<CancelToken>,
    /// The application is about to end, so no run may start.
    closing: bool,
}

impl Cleanups {
    pub(crate) fn of_current_user() -> Self {
        Self::new(Cleaner::of_current_user().map_err(|error| describe(&error)))
    }

    pub(crate) fn new(cleaner: Result<Cleaner, String>) -> Self {
        Self {
            cleaner,
            state: Arc::default(),
            idle: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Every change is a single assignment, so a panic cannot leave the data half done.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cleaner(&self) -> Result<&Cleaner, CommandError> {
        self.cleaner
            .as_ref()
            .map_err(|message| CommandError::new(ErrorCode::CleanupFailed, message))
    }

    /// Finds out what became of the items of an interrupted run. This blocks.
    pub(crate) fn recover(&self, database: &Path) {
        // Without a database nothing was ever cleaned up, and none is made just to find that out.
        if !database.exists() {
            return;
        }
        if let Ok(cleaner) = &self.cleaner {
            // Also fails while another cleanup runs. The next run or start tries again.
            let _ = cleaner.recover();
        }
    }

    /// Makes a plan of what was picked in a result, and a preview of it. This blocks.
    pub(crate) fn preview(
        &self,
        scans: &Scans,
        scan_id: u64,
        choices: &[Choice],
    ) -> Result<CleanupPreview, CommandError> {
        self.make_preview(Some((scans, scan_id)), |cleaner, cancel| {
            let plan = scans.plan(scan_id, choices)?;
            Ok(cleaner.preview(plan, cancel)?)
        })
    }

    pub(crate) fn preview_restore(
        &self,
        items: &[ItemId],
        beside: bool,
        create_folders: bool,
    ) -> Result<CleanupPreview, CommandError> {
        self.make_preview(None, |cleaner, _| {
            Ok(cleaner.preview_restore(items, beside, create_folders)?)
        })
    }

    pub(crate) fn preview_purge(&self, items: &[ItemId]) -> Result<CleanupPreview, CommandError> {
        self.make_preview(None, |cleaner, _| Ok(cleaner.preview_purge(items)?))
    }

    /// Makes a preview and lets it wait for its approval. A newer call takes the place of an older one,
    /// so only what is on the screen can be approved. `scan` is what the preview is made from.
    fn make_preview(
        &self,
        scan: Option<(&Scans, u64)>,
        make: impl FnOnce(&Cleaner, &CancelToken) -> Result<Preview, CommandError>,
    ) -> Result<CleanupPreview, CommandError> {
        let cleaner = self.cleaner()?;
        let cancel = CancelToken::default();
        let replaced = {
            let mut state = self.lock();
            std::mem::replace(&mut state.newest, cancel.clone()).cancel();
            state.pending.take()
        };
        drop(replaced);

        let outcome = make(cleaner, &cancel);

        // Looked at and stored under one lock, so that nothing can happen in between.
        let mut state = self.lock();
        if cancel.is_cancelled() {
            return Err(outdated("this preview was stopped"));
        }
        let preview = outcome?;
        if scan.is_some_and(|(scans, scan_id)| !scans.results().is_kept(scan_id)) {
            return Err(scanned_again());
        }
        let shown = preview.describe();
        state.pending = Some((preview, scan.map(|(_, scan_id)| scan_id)));
        Ok(shown)
    }

    /// Passes the events of a scan on. When it finishes, its result has replaced the one before it, and
    /// a preview that was made from that one is dropped.
    pub(crate) fn watching(
        &self,
        scans: Scans,
        mut emit: impl FnMut(ScanEvent) -> bool + Send + 'static,
    ) -> impl FnMut(ScanEvent) -> bool + Send + 'static {
        let cleanups = self.clone();
        move |event| {
            if matches!(
                event,
                ScanEvent::Finished { .. } | ScanEvent::DiskFinished { .. }
            ) {
                cleanups.forget_outdated(&scans);
            }
            emit(event)
        }
    }

    /// Drops the waiting preview if its scan is no longer the kept result, which also frees its memory.
    fn forget_outdated(&self, scans: &Scans) {
        let outdated = self.lock().pending.take_if(|(_, scan_id)| {
            scan_id.is_some_and(|scan_id| !scans.results().is_kept(scan_id))
        });
        drop(outdated);
    }

    /// Carries out the preview with this code on a thread of its own. It can be used once.
    pub(crate) fn run(
        &self,
        scans: &Scans,
        code: &str,
        mut emit: impl FnMut(CleanupEvent) + Send + 'static,
    ) -> Result<(), CommandError> {
        let cleaner = self.cleaner()?.clone();
        let cancel = CancelToken::default();
        let mut state = self.lock();
        if state.running.is_some() {
            let message = "another cleanup is running. Wait until it is done";
            return Err(CommandError::new(ErrorCode::CleanupRunning, message));
        }
        if state.closing {
            let message = "ReclaimFS is closing";
            return Err(CommandError::new(ErrorCode::CleanupFailed, message));
        }
        let Some((preview, scan_id)) = state.pending.take() else {
            return Err(outdated("this preview is no longer valid"));
        };
        // Under the same lock as the taking. A scan that finishes from here on is too late to matter,
        // because every item is checked again.
        if scan_id.is_some_and(|scan_id| !scans.results().is_kept(scan_id)) {
            return Err(scanned_again());
        }
        let approved = preview.approve(code)?;
        state.running = Some(cancel.clone());
        drop(state);

        let cleanups = self.clone();
        let started = thread::Builder::new()
            .name("cleanup".into())
            .spawn(move || {
                // A panic must reach the UI. What was under way is in the journal.
                let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
                    cleaner.run(approved, &cancel, |progress| {
                        emit(CleanupEvent::Progress(progress));
                    })
                }));
                let last = match outcome {
                    Ok(Ok(report)) => CleanupEvent::Finished { report },
                    Ok(Err(error)) => CleanupEvent::Failed {
                        error: error.into(),
                    },
                    Err(_) => {
                        let message =
                            "the cleanup stopped unexpectedly. The history says what it did";
                        CleanupEvent::Failed {
                            error: CommandError::new(ErrorCode::CleanupFailed, message),
                        }
                    }
                };
                // Before the event, so that the UI can start the next one as soon as it has it.
                cleanups.end_run();
                emit(last);
            });
        started.map(drop).map_err(|error| {
            self.end_run();
            let message = format!("could not start the cleanup: {error}");
            CommandError::new(ErrorCode::CleanupFailed, message)
        })
    }

    fn end_run(&self) {
        self.lock().running = None;
        self.idle.notify_all();
    }

    /// Stops the run before its next item, stops a preview that is being made, and drops the one that
    /// waits. Does nothing about what is not there.
    pub(crate) fn cancel(&self) {
        let waiting = {
            let mut state = self.lock();
            state.newest.cancel();
            if let Some(running) = &state.running {
                running.cancel();
            }
            state.pending.take()
        };
        drop(waiting);
    }

    /// Prepares for the end of the application: no run starts from now on, and the one that is under
    /// way stops before its next item. Returns whether there is one to wait for.
    pub(crate) fn stop_for_exit(&self) -> bool {
        self.lock().closing = true;
        self.cancel();
        self.lock().running.is_some()
    }

    /// Waits until no run is under way, but not longer than `limit`. Returns whether none is.
    pub(crate) fn wait_until_idle(&self, limit: Duration) -> bool {
        let (state, _) = self
            .idle
            .wait_timeout_while(self.lock(), limit, |state| state.running.is_some())
            .unwrap_or_else(PoisonError::into_inner);
        state.running.is_none()
    }

    pub(crate) fn history(&self) -> Result<CleanupHistory, CommandError> {
        Ok(self.cleaner()?.history()?)
    }
}

/// The answer for a preview that cannot be approved.
fn outdated(why: &str) -> CommandError {
    let message = format!("{why}. Make a new one");
    CommandError::new(ErrorCode::PreviewOutdated, message)
}

fn scanned_again() -> CommandError {
    outdated("the folder was scanned again since this preview")
}

#[cfg(test)]
mod tests;
