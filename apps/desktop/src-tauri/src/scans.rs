//! The folders the user picked, the scans that are running and the result of the last finished one.
//!
//! Nothing here knows about Tauri: events go to a closure, so tests need no window.

mod results;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use reclaimfs_core::scan::{self, CancelToken, Progress, ScanError, ScanOptions, ScanReport};
use serde::Serialize;

use crate::error::{CommandError, ErrorCode};
use crate::scans::results::Results;

/// How many of the largest entries a report lists.
const LARGEST_ENTRIES: usize = 10;

/// How many unreadable directories a report lists, so that the message stays small.
const LISTED_UNREADABLE: usize = 100;

/// A picked folder, as the UI knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct ScanRoot {
    pub(crate) id: usize,
    /// For display only. The path itself stays in [`Scans`].
    pub(crate) path: String,
}

/// What a scan tells the UI: any number of `Progress`, then exactly one of the others.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum ScanEvent {
    Progress(Progress),
    #[serde(rename_all = "camelCase")]
    Finished {
        /// Further questions about the result refer to it by this id.
        scan_id: u64,
        report: Box<ScanReport>,
    },
    Cancelled,
    Failed {
        error: CommandError,
    },
}

/// The application state. Clones share it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Scans {
    registry: Arc<Mutex<Registry>>,
    /// Apart from the registry, so that questions about a result never wait for it.
    results: Arc<Results>,
}

#[derive(Debug, Default)]
struct Registry {
    /// Picked folders. The id of a folder is its position.
    roots: Vec<PathBuf>,
    last_scan_id: u64,
    running: HashMap<u64, Running>,
}

#[derive(Debug)]
struct Running {
    /// Device number of the root, or `None` if the root could not be read and nothing is scanned.
    device: Option<u64>,
    cancel: CancelToken,
}

/// Removes a scan from the registry when dropped, so that its volume can be scanned again.
struct Reservation {
    scans: Scans,
    id: u64,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.scans.lock().running.remove(&self.id);
    }
}

impl Scans {
    fn lock(&self) -> MutexGuard<'_, Registry> {
        // Every change is a single insert or remove, so a panic cannot leave the data half done.
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What can be asked about the last finished scan.
    pub(crate) fn results(&self) -> &Results {
        &self.results
    }

    /// Remembers a folder that the user picked.
    pub(crate) fn add_root(&self, path: PathBuf) -> ScanRoot {
        let display = path.to_string_lossy().into_owned();
        let mut registry = self.lock();
        registry.roots.push(path);
        ScanRoot {
            id: registry.roots.len() - 1,
            path: display,
        }
    }

    /// Scans a picked folder on a thread of its own and returns the id of the scan.
    ///
    /// `emit` returns whether the event could be delivered. If not, the scan is cancelled.
    pub(crate) fn start(
        &self,
        root_id: usize,
        emit: impl FnMut(ScanEvent) -> bool + Send + 'static,
    ) -> Result<u64, CommandError> {
        let root = self.lock().roots.get(root_id).cloned().ok_or_else(|| {
            CommandError::new(ErrorCode::UnknownRoot, "this folder has not been picked")
        })?;
        // Outside the lock, because a disk that stopped responding can block the call.
        let device = fs::metadata(&root).map(|metadata| metadata.dev());
        let cancel = CancelToken::default();
        let reservation = self.reserve(device.as_ref().ok().copied(), cancel.clone())?;
        let id = reservation.id;

        thread::Builder::new()
            .name("scan".into())
            .spawn(move || run(&root, device.map(drop), &cancel, reservation, emit))
            .map_err(|error| {
                let message = format!("could not start the scan: {error}");
                CommandError::new(ErrorCode::ScanFailed, message)
            })?;
        Ok(id)
    }

    /// Stops a scan. Does nothing if there is no running scan with this id.
    pub(crate) fn cancel(&self, scan_id: u64) {
        if let Some(running) = self.lock().running.get(&scan_id) {
            running.cancel.cancel();
        }
    }

    fn reserve(
        &self,
        device: Option<u64>,
        cancel: CancelToken,
    ) -> Result<Reservation, CommandError> {
        let mut registry = self.lock();
        if device.is_some() && registry.running.values().any(|scan| scan.device == device) {
            return Err(CommandError::new(
                ErrorCode::ScanAlreadyRunning,
                "a scan of this volume is already running",
            ));
        }
        registry.last_scan_id += 1;
        let id = registry.last_scan_id;
        registry.running.insert(id, Running { device, cancel });
        Ok(Reservation {
            scans: self.clone(),
            id,
        })
    }
}

/// The body of the scan thread. `root_readable` is what reading the root reported before the start.
fn run(
    root: &Path,
    root_readable: io::Result<()>,
    cancel: &CancelToken,
    reservation: Reservation,
    mut emit: impl FnMut(ScanEvent) -> bool,
) {
    // A panic must reach the UI as a failure. The closure shares nothing that is used afterwards in a
    // half-changed state: `emit` only sends messages.
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
        root_readable.map_err(|source| ScanError::Root {
            path: root.to_path_buf(),
            source,
        })?;
        let scan = scan::scan(root, &ScanOptions::default(), cancel, |progress| {
            if !emit(ScanEvent::Progress(progress)) {
                cancel.cancel();
            }
        })?;
        let report = scan.report(LARGEST_ENTRIES);
        Ok((scan, report))
    }));
    let last = match outcome {
        Ok(Ok((scan, report))) => {
            // Before the event, because the UI asks about the result as soon as it has it.
            reservation.scans.results.keep(reservation.id, scan);
            finished(reservation.id, report)
        }
        Ok(Err(ScanError::Cancelled)) => ScanEvent::Cancelled,
        Ok(Err(error)) => ScanEvent::Failed {
            error: error.into(),
        },
        Err(_) => ScanEvent::Failed {
            error: CommandError::new(ErrorCode::ScanFailed, "the scan stopped unexpectedly"),
        },
    };
    // Before the last event, so that the UI can start the next scan as soon as it has it.
    drop(reservation);
    // There is nothing left to cancel if this cannot be delivered.
    emit(last);
}

fn finished(scan_id: u64, mut report: ScanReport) -> ScanEvent {
    report.unreadable.truncate(LISTED_UNREADABLE);
    ScanEvent::Finished {
        scan_id,
        report: Box::new(report),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::time::Duration;

    use reclaimfs_core::scan::{EntryInfo, UnreadableDirectory};
    use reclaimfs_core::tree::Kind;
    use serde_json::json;

    use super::*;

    pub(super) const TIMEOUT: Duration = Duration::from_secs(10);

    /// A directory with a file and a subdirectory, removed again when dropped.
    pub(super) struct Fixture(pub(super) PathBuf);

    impl Fixture {
        pub(super) fn new(name: &str) -> Self {
            let name = format!("reclaimfs-desktop-{}-{name}", std::process::id());
            let path = std::env::temp_dir().join(name);
            fs::create_dir(&path).unwrap();
            fs::create_dir(path.join("web-app")).unwrap();
            fs::File::create_new(path.join("notes")).unwrap();
            Self(path)
        }
    }

    impl Drop for Fixture {
        #[expect(
            clippy::disallowed_methods,
            reason = "removes the fixture that this test created"
        )]
        fn drop(&mut self) {
            // Some tests have removed it already.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A scan that waits at its first progress message until it is released.
    pub(super) struct Held {
        pub(super) id: u64,
        release: Sender<()>,
        events: Receiver<ScanEvent>,
    }

    impl Held {
        /// With `panics`, the scan thread panics once it is released.
        pub(super) fn start(scans: &Scans, root: usize, panics: bool) -> Self {
            let (release, released) = mpsc::channel();
            let (sender, events) = mpsc::channel();
            let mut first = true;
            let id = scans
                .start(root, move |event| {
                    let hold = std::mem::take(&mut first);
                    sender.send(event).unwrap();
                    if hold {
                        released.recv_timeout(TIMEOUT).unwrap();
                        assert!(!panics, "the scan thread panics on purpose");
                    }
                    true
                })
                .unwrap();
            // Wait until the thread is inside the scan.
            let started = events.recv_timeout(TIMEOUT).unwrap();
            assert!(matches!(started, ScanEvent::Progress(_)), "{started:?}");
            Self {
                id,
                release,
                events,
            }
        }

        /// Lets the scan continue and returns everything after its first message.
        pub(super) fn finish(self) -> Vec<ScanEvent> {
            self.release.send(()).unwrap();
            rest(&self.events)
        }
    }

    /// Receives until the scan thread has dropped its sender.
    fn rest(events: &Receiver<ScanEvent>) -> Vec<ScanEvent> {
        let mut received = Vec::new();
        loop {
            match events.recv_timeout(TIMEOUT) {
                Ok(event) => received.push(event),
                Err(mpsc::RecvTimeoutError::Disconnected) => return received,
                Err(mpsc::RecvTimeoutError::Timeout) => panic!("the scan did not end"),
            }
        }
    }

    pub(super) fn scan_all(scans: &Scans, root: usize) -> Vec<ScanEvent> {
        let (sender, events) = mpsc::channel();
        scans
            .start(root, move |event| sender.send(event).is_ok())
            .unwrap();
        rest(&events)
    }

    fn is_final(event: &ScanEvent) -> bool {
        !matches!(event, ScanEvent::Progress(_))
    }

    fn assert_free(scans: &Scans, root: usize) {
        let events = scan_all(scans, root);
        assert!(
            matches!(events.last(), Some(ScanEvent::Finished { .. })),
            "{events:?}"
        );
    }

    fn failure(events: &[ScanEvent]) -> ErrorCode {
        match events {
            [.., ScanEvent::Failed { error }] => error.code,
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn a_picked_folder_has_an_id_and_a_path_for_display() {
        let scans = Scans::default();
        scans.add_root("/data".into());
        let root = scans.add_root("/data/ml-lab".into());
        assert_eq!(
            serde_json::to_value(&root).unwrap(),
            json!({ "id": 1, "path": "/data/ml-lab" }),
        );
    }

    #[test]
    fn a_scan_sends_progress_and_then_one_final_event() {
        let fixture = Fixture::new("events");
        let scans = Scans::default();
        let root = scans.add_root(fixture.0.clone());

        let events = scan_all(&scans, root.id);

        assert!(matches!(events[0], ScanEvent::Progress(_)), "{events:?}");
        assert_eq!(events.iter().filter(|event| is_final(event)).count(), 1);
        let Some(ScanEvent::Finished { report, .. }) = events.last() else {
            panic!("expected a report, got {events:?}");
        };
        assert_eq!((report.file_count, report.directory_count), (1, 2));
        assert_eq!(report.largest.len(), 2);
    }

    #[test]
    fn a_second_scan_of_a_volume_is_rejected_until_the_first_has_finished() {
        let fixture = Fixture::new("second");
        let scans = Scans::default();
        let root = scans.add_root(fixture.0.clone()).id;
        // Another folder on the same filesystem.
        let other = scans.add_root(fixture.0.join("web-app")).id;
        let first = Held::start(&scans, root, false);

        let error = scans.start(other, |_| true).unwrap_err();
        assert_eq!(error.code, ErrorCode::ScanAlreadyRunning);

        let events = first.finish();
        assert!(matches!(events.last(), Some(ScanEvent::Finished { .. })));
        assert_free(&scans, other);
    }

    #[test]
    fn a_cancelled_scan_says_so_and_frees_the_volume() {
        let fixture = Fixture::new("cancel");
        let scans = Scans::default();
        let root = scans.add_root(fixture.0.clone()).id;
        let scan = Held::start(&scans, root, false);

        scans.cancel(scan.id + 1);
        scans.cancel(scan.id);
        let id = scan.id;

        assert_eq!(scan.finish(), [ScanEvent::Cancelled]);
        scans.cancel(id);
        assert_free(&scans, root);
    }

    #[test]
    fn a_scan_is_cancelled_when_its_events_cannot_be_delivered() {
        let fixture = Fixture::new("undelivered");
        let scans = Scans::default();
        let root = scans.add_root(fixture.0.clone()).id;
        let (sender, events) = mpsc::channel();

        scans
            .start(root, move |event| {
                sender.send(event).unwrap();
                false
            })
            .unwrap();

        let events = rest(&events);
        assert_eq!(events.last(), Some(&ScanEvent::Cancelled), "{events:?}");
    }

    #[test]
    fn a_root_that_was_deleted_fails_and_blocks_nothing() {
        let fixture = Fixture::new("deleted");
        let gone = Fixture::new("deleted-root");
        let scans = Scans::default();
        let root = scans.add_root(fixture.0.clone()).id;
        let missing = scans.add_root(gone.0.clone()).id;
        drop(gone);

        let events = scan_all(&scans, missing);

        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(failure(&events), ErrorCode::RootUnavailable);
        assert!(scans.lock().running.is_empty());
        assert_free(&scans, root);
    }

    #[test]
    fn a_root_that_is_a_file_fails_and_frees_the_volume() {
        let fixture = Fixture::new("file");
        let scans = Scans::default();
        let root = scans.add_root(fixture.0.clone()).id;
        let file = scans.add_root(fixture.0.join("notes")).id;

        assert_eq!(failure(&scan_all(&scans, file)), ErrorCode::RootUnavailable);
        assert_free(&scans, root);
    }

    #[test]
    fn a_panic_in_the_scan_thread_is_a_failure_and_frees_the_volume() {
        let fixture = Fixture::new("panic");
        let scans = Scans::default();
        let root = scans.add_root(fixture.0.clone()).id;

        let events = Held::start(&scans, root, true).finish();

        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(failure(&events), ErrorCode::ScanFailed);
        assert_free(&scans, root);
    }

    #[test]
    fn the_volume_is_free_when_the_final_event_arrives() {
        let fixture = Fixture::new("free-first");
        let scans = Scans::default();
        let root = scans.add_root(fixture.0.clone()).id;
        let (sender, free) = mpsc::channel();
        let registry = scans.clone();

        scans
            .start(root, move |event| {
                if is_final(&event) {
                    sender.send(registry.lock().running.is_empty()).unwrap();
                }
                true
            })
            .unwrap();

        assert!(free.recv_timeout(TIMEOUT).unwrap());
    }

    #[test]
    fn an_unknown_root_is_rejected() {
        let error = Scans::default().start(0, |_| true).unwrap_err();
        assert_eq!(error.code, ErrorCode::UnknownRoot);
    }

    fn report(unreadable: usize) -> ScanReport {
        ScanReport {
            root: "/data".into(),
            allocated_bytes: 8192,
            apparent_bytes: 100,
            file_count: 1,
            directory_count: 2,
            complete: false,
            unreadable_count: unreadable,
            unreadable: (0..unreadable)
                .map(|index| UnreadableDirectory {
                    path: format!("/data/{index}").into(),
                    reason: "permission denied".into(),
                })
                .collect(),
            volume: None,
            vanished_count: 3,
            largest: vec![EntryInfo {
                name: "web-app".into(),
                kind: Kind::Directory,
                allocated_bytes: 4096,
                apparent_bytes: 100,
                file_count: 1,
                modified: 7,
                complete: true,
                hard_linked: false,
                counted_elsewhere: false,
                boundary: None,
                mounted: None,
            }],
            elapsed_ms: 5,
        }
    }

    #[test]
    fn progress_serializes_to_the_documented_json() {
        let event = ScanEvent::Progress(Progress {
            entries: 7,
            allocated_bytes: 4096,
            current_directory: "/data/web-app".into(),
            fraction: None,
        });
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({
                "type": "progress",
                "entries": 7,
                "allocatedBytes": 4096,
                "currentDirectory": "/data/web-app",
                "fraction": null,
            }),
        );
    }

    #[test]
    fn finished_serializes_to_the_documented_json() {
        assert_eq!(
            serde_json::to_value(finished(4, report(1))).unwrap(),
            json!({
                "type": "finished",
                "scanId": 4,
                "report": {
                    "root": "/data",
                    "allocatedBytes": 8192,
                    "apparentBytes": 100,
                    "fileCount": 1,
                    "directoryCount": 2,
                    "complete": false,
                    "unreadableCount": 1,
                    "unreadable": [{ "path": "/data/0", "reason": "permission denied" }],
                    "volume": null,
                    "vanishedCount": 3,
                    "largest": [{
                        "name": "web-app",
                        "kind": "directory",
                        "allocatedBytes": 4096,
                        "apparentBytes": 100,
                        "fileCount": 1,
                        "modified": 7,
                        "complete": true,
                        "hardLinked": false,
                        "countedElsewhere": false,
                        "boundary": null,
                        "mounted": null,
                    }],
                    "elapsedMs": 5,
                },
            }),
        );
    }

    #[test]
    fn cancelled_and_failed_serialize_to_the_documented_json() {
        assert_eq!(
            serde_json::to_value(ScanEvent::Cancelled).unwrap(),
            json!({ "type": "cancelled" }),
        );
        let failed = ScanEvent::Failed {
            error: CommandError::new(ErrorCode::ScanFailed, "it broke"),
        };
        assert_eq!(
            serde_json::to_value(failed).unwrap(),
            json!({ "type": "failed", "error": { "code": "scan_failed", "message": "it broke" } }),
        );
    }

    #[test]
    fn a_report_lists_at_most_100_unreadable_directories_and_counts_all() {
        let ScanEvent::Finished { report, .. } = finished(1, report(101)) else {
            panic!("expected a report");
        };
        assert_eq!(
            (report.unreadable.len(), report.unreadable_count),
            (100, 101)
        );
    }
}
