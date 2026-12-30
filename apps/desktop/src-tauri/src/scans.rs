//! The folders the user picked, the scans that are running and the result of the last finished one.
//!
//! Nothing here knows about Tauri: events go to a closure, so tests need no window.

mod analysis;
mod browser;
mod disk;
mod duplicates;
mod history;
mod results;

use std::collections::HashMap;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use reclaimfs_core::detect::{self, AnalysisOptions, Places};
use reclaimfs_core::plan::{self, Choice, Plan};
use reclaimfs_core::scan::{self, CancelToken, Progress, Scan, ScanError, ScanReport};
use reclaimfs_core::tree::NodeId;
use serde::Serialize;

use crate::error::{CommandError, ErrorCode};
use crate::scans::results::Results;
use crate::settings::{SettingsReport, UserSettings};

pub(crate) use crate::scans::analysis::AnalysisReport;
pub(crate) use crate::scans::duplicates::DuplicateEvent;
#[cfg(test)]
pub(crate) use crate::scans::history::Place;
pub(crate) use crate::scans::history::{ComparisonReport, History, ScannedFolder};
#[cfg(test)]
pub(crate) use browser::{BrowseEntry, Shortcut};
pub(crate) use browser::{BrowsePage, Drive, Listing};
pub(crate) use disk::DiskReport;
#[cfg(test)]
pub(crate) use disk::PartitionReport;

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
    DiskFinished {
        report: DiskReport,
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
    browser: Arc<Mutex<browser::Browser>>,
    /// Apart from the registry, so that questions about a result never wait for it.
    results: Arc<Results>,
    settings: UserSettings,
    /// Where the database is. `None` without a home directory, and in the default, so that no test
    /// opens the database of the user by chance.
    store: Option<PathBuf>,
    /// Where the things of the user are, if not where they are for the current user.
    places: Option<Places>,
}

#[derive(Debug, Default)]
struct Registry {
    /// Picked folders. The id of a folder is its position.
    roots: Vec<Root>,
    last_scan_id: u64,
    running: HashMap<u64, Running>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Root {
    path: PathBuf,
    /// Set only for a disk chosen from the list, never inferred from a display string.
    mount_id: Option<u64>,
    disk: Option<reclaimfs_core::volumes::PhysicalDisk>,
}

#[derive(Debug)]
struct Running {
    /// Device number of the root, or `None` if the root could not be read and nothing is scanned.
    device: Option<u64>,
    whole_disk: bool,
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
    pub(crate) fn new(settings: UserSettings, store: Option<PathBuf>) -> Self {
        Self {
            settings,
            store,
            ..Self::default()
        }
    }

    fn places(&self) -> Places {
        self.places.clone().unwrap_or_else(Places::current)
    }

    /// Takes these places instead of those of the current user.
    #[cfg(test)]
    pub(crate) fn in_places(mut self, places: Places) -> Self {
        self.places = Some(places);
        self
    }

    pub(crate) fn settings(&self) -> &UserSettings {
        &self.settings
    }

    fn lock(&self) -> MutexGuard<'_, Registry> {
        // Every change is a single insert or remove, so a panic cannot leave the data half done.
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What can be asked about the last finished scan.
    pub(crate) fn results(&self) -> &Results {
        &self.results
    }

    /// What developer tools have put into the scanned folder, and what all of it is for. It is
    /// computed once for each result, and again when the folders to keep have changed. This blocks.
    pub(crate) fn analysis(&self, scan_id: u64) -> Result<AnalysisReport, CommandError> {
        let keep = self.settings.load()?.kept_folders();
        self.analysis_keeping(scan_id, keep)
    }

    fn analysis_keeping(
        &self,
        scan_id: u64,
        keep: Vec<PathBuf>,
    ) -> Result<AnalysisReport, CommandError> {
        self.results.analysis(scan_id, keep, |scan, keep, cancel| {
            let options = AnalysisOptions {
                places: self.places(),
                keep: keep.to_vec(),
                now: unix_seconds(),
            };
            detect::analyse(scan, &options, cancel)
        })
    }

    /// A plan of what the user picked in a result. This blocks, and holds no lock while it does.
    ///
    /// It looks at the analysis that the UI got, which is cut to the 2,000 findings that free the
    /// most. What is not in it cannot be shown, so it cannot have been picked. A choice of it would be
    /// left out.
    pub(crate) fn plan(&self, scan_id: u64, choices: &[Choice]) -> Result<Plan, CommandError> {
        let scan = self.results.scan(scan_id)?;
        if scan.tree.is_disk() {
            return Err(CommandError::new(
                ErrorCode::InvalidEntry,
                "Scan a volume separately before cleanup.",
            ));
        }
        // Read once, so that the analysis and the plan keep the same folders.
        let keep = self.settings.load()?.kept_folders();
        let report = self.analysis_keeping(scan_id, keep.clone())?;
        let found = self.results.found(scan_id)?;
        let options = AnalysisOptions {
            places: self.places(),
            keep,
            now: unix_seconds(),
        };
        let duplicates = found.as_ref().map(|(_, found)| found.duplicates());
        Ok(plan::propose(
            &scan,
            &report.analysis,
            duplicates,
            choices,
            &options,
        ))
    }

    /// Never suggests anything in a folder of the scan for removal.
    pub(crate) fn keep_folder(
        &self,
        scan_id: u64,
        directory: NodeId,
    ) -> Result<SettingsReport, CommandError> {
        let path = self.results.path(scan_id, directory)?;
        Ok(self.settings.change(|file| file.keep(&path))?)
    }

    /// Remembers a folder that can be scanned. A folder that is known keeps its id.
    pub(crate) fn add_root(&self, path: PathBuf) -> ScanRoot {
        self.register(path, None)
    }

    fn register(&self, path: PathBuf, mount_id: Option<u64>) -> ScanRoot {
        self.remember(Root {
            path,
            mount_id,
            disk: None,
        })
    }

    fn remember(&self, picked: Root) -> ScanRoot {
        let display = picked.path.to_string_lossy().into_owned();
        let mut registry = self.lock();
        let known = registry.roots.iter().position(|root| *root == picked);
        let id = known.unwrap_or_else(|| {
            registry.roots.push(picked);
            registry.roots.len() - 1
        });
        ScanRoot { id, path: display }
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
        let device = if root.disk.is_some() {
            Ok(None)
        } else {
            check_drive(&root.path, root.mount_id)
                .and_then(|()| fs::metadata(&root.path).map(|metadata| Some(metadata.dev())))
        };
        let cancel = CancelToken::default();
        let reservation = self.reserve(
            device.as_ref().ok().copied().flatten(),
            root.disk.is_some(),
            cancel.clone(),
        )?;
        let id = reservation.id;

        let settings = self.settings.clone();
        thread::Builder::new()
            .name("scan".into())
            .spawn(move || {
                let root_readable = device.map(drop);
                run(&root, root_readable, &settings, &cancel, reservation, emit);
            })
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
        whole_disk: bool,
        cancel: CancelToken,
    ) -> Result<Reservation, CommandError> {
        let mut registry = self.lock();
        if registry.running.values().any(|scan| {
            whole_disk || scan.whole_disk || (device.is_some() && scan.device == device)
        }) {
            return Err(CommandError::new(
                ErrorCode::ScanAlreadyRunning,
                "a scan of this volume is already running",
            ));
        }
        registry.last_scan_id += 1;
        let id = registry.last_scan_id;
        registry.running.insert(
            id,
            Running {
                device,
                whole_disk,
                cancel,
            },
        );
        Ok(Reservation {
            scans: self.clone(),
            id,
        })
    }
}

fn check_drive(path: &Path, mount_id: Option<u64>) -> io::Result<()> {
    match mount_id {
        Some(id) => reclaimfs_core::volumes::check_mount(path, id),
        None => Ok(()),
    }
}

/// The present, in Unix seconds.
fn unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Why a scan, or a search in its result, has no result.
enum Stopped {
    Cancelled,
    Failed(CommandError),
}

impl From<ScanError> for Stopped {
    fn from(error: ScanError) -> Self {
        match error {
            ScanError::Cancelled => Self::Cancelled,
            error => Self::Failed(error.into()),
        }
    }
}

/// Scans the folder, leaving out what the settings exclude.
fn scan_root(
    root: &Path,
    root_readable: io::Result<()>,
    settings: &UserSettings,
    cancel: &CancelToken,
    emit: &mut impl FnMut(ScanEvent) -> bool,
) -> Result<(Scan, ScanReport), Stopped> {
    root_readable.map_err(|source| ScanError::Root {
        path: root.to_path_buf(),
        source,
    })?;
    // Without them, what the user wants left out would be scanned.
    let options = settings
        .load()
        .map_err(|error| Stopped::Failed(error.into()))?
        .scan_options();
    let scan = scan::scan(root, &options, cancel, |progress| {
        if !emit(ScanEvent::Progress(progress)) {
            cancel.cancel();
        }
    })?;
    let report = scan.report(LARGEST_ENTRIES);
    Ok((scan, report))
}

/// The body of the scan thread. `root_readable` is what reading the root reported before the start.
fn run(
    root: &Root,
    root_readable: io::Result<()>,
    settings: &UserSettings,
    cancel: &CancelToken,
    reservation: Reservation,
    mut emit: impl FnMut(ScanEvent) -> bool,
) {
    // A panic must reach the UI as a failure. The closure shares nothing that is used afterwards in a
    // half-changed state: `emit` only sends messages.
    let mut unsaved = None;
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
        if let Some(disk) = &root.disk {
            let (scan, report) =
                reservation
                    .scans
                    .scan_disk(disk, reservation.id, cancel, &mut emit)?;
            let kept = reservation.scans.results.keep(reservation.id, scan);
            unsaved = Some((kept, unix_seconds()));
            return Ok(ScanEvent::DiskFinished { report });
        }
        let result = scan_root(&root.path, root_readable, settings, cancel, &mut emit)?;
        check_drive(&root.path, root.mount_id).map_err(|source| ScanError::Root {
            path: root.path.clone(),
            source,
        })?;
        let (scan, report) = result;
        let kept = reservation.scans.results.keep(reservation.id, scan);
        unsaved = Some((kept, unix_seconds()));
        Ok(finished(reservation.id, report))
    }));
    let last = match outcome {
        Ok(Ok(event)) => event,
        Ok(Err(Stopped::Cancelled)) => ScanEvent::Cancelled,
        Ok(Err(Stopped::Failed(error))) => ScanEvent::Failed { error },
        Err(_) => ScanEvent::Failed {
            error: CommandError::new(ErrorCode::ScanFailed, "the scan stopped unexpectedly"),
        },
    };
    let scans = reservation.scans.clone();
    // Before the last event, so that the UI can start the next scan as soon as it has it.
    drop(reservation);
    // There is nothing left to cancel if this cannot be delivered.
    emit(last);
    // After the event, so that the result does not wait for the database.
    if let Some((unsaved, ended_at)) = unsaved {
        let saved = scans.save(&unsaved.scan, ended_at);
        unsaved.end(saved);
    }
}

fn finished(scan_id: u64, mut report: ScanReport) -> ScanEvent {
    report.unreadable.truncate(LISTED_UNREADABLE);
    ScanEvent::Finished {
        scan_id,
        report: Box::new(report),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::time::Duration;

    use reclaimfs_core::scan::{EntryInfo, UnreadableDirectory};
    use reclaimfs_core::settings::SettingsFile;
    use reclaimfs_core::tree::Kind;
    use serde_json::json;

    use super::*;

    pub(super) const TIMEOUT: Duration = Duration::from_secs(10);

    /// A directory with a file and a subdirectory, removed again when dropped.
    pub(crate) struct Fixture(pub(crate) PathBuf);

    impl Fixture {
        pub(crate) fn new(name: &str) -> Self {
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

    /// Scans with settings in the returned directory.
    pub(super) fn with_settings(name: &str) -> (Scans, Fixture) {
        let directory = Fixture::new(name);
        let file = SettingsFile::new(&directory.0, None);
        let store = directory.0.join("reclaimfs.db");
        (Scans::new(UserSettings::new(file), Some(store)), directory)
    }

    #[test]
    fn a_scan_leaves_out_what_the_settings_exclude() {
        let fixture = Fixture::new("excluded");
        fs::File::create_new(fixture.0.join("disk.iso")).unwrap();
        fs::File::create_new(fixture.0.join("web-app/bundle")).unwrap();
        let (scans, _settings) = with_settings("excluded-settings");
        let settings = scans.settings();
        settings.change(|file| file.exclude_name("*.iso")).unwrap();
        settings
            .change(|file| file.exclude_path(&fixture.0.join("web-app")))
            .unwrap();
        let root = scans.add_root(fixture.0.clone()).id;

        let events = scan_all(&scans, root);

        let Some(ScanEvent::Finished { report, .. }) = events.last() else {
            panic!("expected a report, got {events:?}");
        };
        assert_eq!((report.file_count, report.excluded_count), (1, 2));
    }

    #[test]
    fn settings_that_are_not_valid_end_the_scan_before_it_starts() {
        let fixture = Fixture::new("unreadable-settings-root");
        let (scans, settings) = with_settings("unreadable-settings");
        fs::create_dir(settings.0.join("reclaimfs")).unwrap();
        let path = settings.0.join("reclaimfs/config.toml");
        fs::File::create_new(&path)
            .unwrap()
            .write_all(b"exclud = []\n")
            .unwrap();
        let root = scans.add_root(fixture.0.clone()).id;

        let events = scan_all(&scans, root);

        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(failure(&events), ErrorCode::SettingsUnreadable);
        assert_eq!(fs::read_to_string(&path).unwrap(), "exclud = []\n");
        assert!(scans.lock().running.is_empty());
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
            excluded_count: 0,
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
                    "excludedCount": 0,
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
