//! The search for duplicates in a result, on a thread of its own.

use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use reclaimfs_core::duplicates::{
    self, DuplicateReport, Duplicates, Listed, SearchError, SearchOptions, SearchProgress,
};
use reclaimfs_core::scan::CancelToken;
use reclaimfs_core::store::{Store, StoreError};
use reclaimfs_core::tree::NodeId;
use serde::Serialize;

use crate::error::{CommandError, ErrorCode, describe};
use crate::scans::{Scans, Stopped, unix_seconds};

/// The most groups in one answer, and the most files of each, whatever the UI asks for.
const MAX_GROUPS: usize = 500;
const MAX_FILES: usize = 100;

/// What a search for duplicates tells the UI: any number of `Progress`, then exactly one of the others.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum DuplicateEvent {
    Progress(SearchProgress),
    /// The groups can be asked for now.
    Finished,
    /// The user or a newer search stopped it, or the result that it belongs to was replaced.
    Cancelled,
    Failed {
        error: CommandError,
    },
}

/// A running search, as those who can stop it see it.
#[derive(Debug)]
pub(super) struct Search {
    cancel: CancelToken,
    /// Wakes the thread of the search while it waits for the analysis.
    wake: Sender<Wake>,
}

impl Search {
    pub(super) fn stop(&self) {
        self.cancel.cancel();
        // Fails only if the thread has ended, and then there is nothing to wake.
        let _ = self.wake.send(Wake::Stopped);
    }

    pub(super) fn is_stopped(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

/// What ends the wait for the analysis.
#[derive(Debug)]
enum Wake {
    /// The folders of programs, or why they are not known.
    Analysed(Result<Vec<NodeId>, CommandError>),
    Stopped,
}

/// What the last finished search of a result has found.
#[derive(Debug)]
pub(super) struct Found {
    duplicates: Duplicates,
    /// Why there was no database. The core does not know when none was given to it.
    store_problem: Option<String>,
}

impl Found {
    pub(super) fn duplicates(&self) -> &Duplicates {
        &self.duplicates
    }
}

impl Scans {
    /// Looks for files of a result that have the same content, on a thread of its own. If a search of
    /// this result is running, the new one takes its place.
    ///
    /// `emit` returns whether the event could be delivered. If not, the search is cancelled.
    pub(crate) fn find_duplicates(
        &self,
        scan_id: u64,
        min_bytes: u64,
        emit: impl FnMut(DuplicateEvent) -> bool + Send + 'static,
    ) -> Result<(), CommandError> {
        let (wake, woken) = mpsc::channel();
        let search = Arc::new(Search {
            cancel: CancelToken::default(),
            wake,
        });
        self.results.begin_search(scan_id, Arc::clone(&search))?;

        let scans = self.clone();
        let running = Arc::clone(&search);
        thread::Builder::new()
            .name("duplicates".into())
            .spawn(move || scans.run_search(scan_id, min_bytes, &running, &woken, emit))
            .map(drop)
            .map_err(|error| {
                self.results.end_search(scan_id, &search, None);
                let message = format!("could not start the search: {error}");
                CommandError::new(ErrorCode::ScanFailed, message)
            })
    }

    /// Stops the search for duplicates in this result. Does nothing if there is none.
    pub(crate) fn cancel_duplicates(&self, scan_id: u64) {
        self.results.cancel_search(scan_id);
    }

    /// The groups of files with the same content that the last search of this result found, from
    /// position `offset` on. `None` if no search has finished yet.
    pub(crate) fn duplicate_groups(
        &self,
        scan_id: u64,
        offset: usize,
        limit: usize,
    ) -> Result<Option<DuplicateReport>, CommandError> {
        let Some((scan, found)) = self.results.found(scan_id)? else {
            return Ok(None);
        };
        // Read each time, so that a folder that is kept from now on counts at once.
        let keep = self.settings.load()?.kept_folders();
        let listed = Listed {
            offset,
            groups: limit.min(MAX_GROUPS),
            files: MAX_FILES,
        };
        let mut report = found.duplicates.report(&scan, &keep, listed);
        report.store_problem = report.store_problem.or_else(|| found.store_problem.clone());
        Ok(Some(report))
    }

    /// The body of the search thread.
    fn run_search(
        &self,
        scan_id: u64,
        min_bytes: u64,
        search: &Arc<Search>,
        woken: &Receiver<Wake>,
        mut emit: impl FnMut(DuplicateEvent) -> bool,
    ) {
        // A panic must reach the UI as a failure. Nothing that it leaves half done is used again.
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
            self.search(scan_id, min_bytes, search, woken, &mut emit)
        }));
        let outcome = outcome.unwrap_or_else(|_| Err(Stopped::Failed(stopped_unexpectedly())));
        let (found, stopped) = match outcome {
            Ok(found) => (Some(found), None),
            Err(stopped) => (None, Some(stopped)),
        };
        // Before the event, because the UI asks for the groups as soon as it has it.
        let last = if self.results.end_search(scan_id, search, found) {
            match stopped {
                None => DuplicateEvent::Finished,
                Some(Stopped::Cancelled) => DuplicateEvent::Cancelled,
                Some(Stopped::Failed(error)) => DuplicateEvent::Failed { error },
            }
        } else {
            DuplicateEvent::Cancelled
        };
        // There is nothing left to cancel if this cannot be delivered.
        emit(last);
    }

    /// Searches the result. It holds the scan no longer than this call.
    fn search(
        &self,
        scan_id: u64,
        min_bytes: u64,
        search: &Search,
        woken: &Receiver<Wake>,
        emit: &mut impl FnMut(DuplicateEvent) -> bool,
    ) -> Result<Found, Stopped> {
        let managed = self.managed_folders(scan_id, search, woken)?;
        // After the wait, so that a replaced result is not kept in memory by a search that waits.
        let scan = self.results.scan(scan_id).map_err(without_result)?;
        let (mut store, store_problem) = if scan.tree.is_disk() {
            (None, None)
        } else {
            open_store(self.store.as_deref())
        };
        let options = SearchOptions {
            min_bytes,
            threads: None,
            now: unix_seconds(),
        };
        let duplicates = duplicates::find(
            &scan,
            &managed,
            &options,
            store.as_mut(),
            &search.cancel,
            |progress| {
                if !search.is_stopped() && !emit(DuplicateEvent::Progress(progress)) {
                    search.cancel.cancel();
                }
            },
        )
        .map_err(|error| match error {
            SearchError::Cancelled => Stopped::Cancelled,
            error => Stopped::Failed(error.into()),
        })?;
        Ok(Found {
            duplicates,
            store_problem,
        })
    }

    /// Waits for the analysis of the result, or until the search is stopped. The analysis runs on a
    /// thread of its own for that, and goes on if the search stops, because the UI may wait for it too.
    fn managed_folders(
        &self,
        scan_id: u64,
        search: &Search,
        woken: &Receiver<Wake>,
    ) -> Result<Vec<NodeId>, Stopped> {
        let scans = self.clone();
        let wake = search.wake.clone();
        thread::Builder::new()
            .name("duplicates-analysis".into())
            .spawn(move || {
                // Without an answer the search would wait forever.
                let answer = panic::catch_unwind(AssertUnwindSafe(|| scans.analysis(scan_id)));
                let managed = match answer {
                    Ok(report) => report.map(|report| report.analysis.managed),
                    Err(_) => Err(stopped_unexpectedly()),
                };
                // Fails if the search was stopped meanwhile.
                let _ = wake.send(Wake::Analysed(managed));
            })
            .map_err(|error| {
                let message = format!("could not start the search: {error}");
                Stopped::Failed(CommandError::new(ErrorCode::ScanFailed, message))
            })?;
        match woken.recv() {
            Ok(Wake::Analysed(managed)) => managed.map_err(without_result),
            // `search` holds a sender, so the channel cannot close before one of the two arrives.
            Ok(Wake::Stopped) | Err(_) => Err(Stopped::Cancelled),
        }
    }
}

/// The database, or why the search has to do without it.
fn open_store(place: Option<&Path>) -> (Option<Store>, Option<String>) {
    match place.ok_or(StoreError::NoHome).and_then(Store::open) {
        Ok(store) => (Some(store), None),
        Err(error) => (None, Some(describe(&error))),
    }
}

/// A result that was replaced ends its search like a cancellation.
fn without_result(error: CommandError) -> Stopped {
    if error.code == ErrorCode::UnknownScan {
        Stopped::Cancelled
    } else {
        Stopped::Failed(error)
    }
}

fn stopped_unexpectedly() -> CommandError {
    CommandError::new(ErrorCode::ScanFailed, "the search stopped unexpectedly")
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io::Write;
    use std::sync::Weak;
    use std::sync::mpsc::RecvTimeoutError;
    use std::thread::JoinHandle;

    use reclaimfs_core::detect::{Analysis, Reclaimable};
    use reclaimfs_core::explore::{Sort, SortKey};
    use serde_json::json;

    use super::super::tests::{Fixture, Held, TIMEOUT, scan_all, with_settings};
    use super::super::{AnalysisReport, ScanEvent};
    use super::*;

    /// Long enough for a search to compare it.
    const LENGTH: usize = 100_000;

    fn write(fixture: &Fixture, name: &str, byte: u8, length: usize) {
        File::create_new(fixture.0.join(name))
            .unwrap()
            .write_all(&vec![byte; length])
            .unwrap();
    }

    /// A folder with two files of the same content.
    fn pair(name: &str) -> Fixture {
        let fixture = Fixture::new(name);
        write(&fixture, "first", 1, LENGTH);
        write(&fixture, "web-app/second", 1, LENGTH);
        fixture
    }

    fn scan_again(scans: &Scans, root: usize) -> u64 {
        match scan_all(scans, root).last() {
            Some(ScanEvent::Finished { scan_id, .. }) => *scan_id,
            other => panic!("expected a report, got {other:?}"),
        }
    }

    /// Scans the folder and returns the root id and the scan id.
    fn scanned(scans: &Scans, fixture: &Fixture) -> (usize, u64) {
        let root = scans.add_root(fixture.0.clone()).id;
        (root, scan_again(scans, root))
    }

    fn is_progress(event: &DuplicateEvent) -> bool {
        matches!(event, DuplicateEvent::Progress(_))
    }

    fn is_final(event: &DuplicateEvent) -> bool {
        !is_progress(event)
    }

    /// A search whose events are collected. It can be held inside `emit`.
    struct Searching {
        release: Sender<()>,
        events: Receiver<DuplicateEvent>,
    }

    impl Searching {
        /// The search waits at the first event for which `hold` is true, until it is released.
        fn start(
            scans: &Scans,
            scan_id: u64,
            min_bytes: u64,
            hold: fn(&DuplicateEvent) -> bool,
        ) -> Self {
            let (release, released) = mpsc::channel();
            let (sender, events) = mpsc::channel();
            let mut waited = false;
            scans
                .find_duplicates(scan_id, min_bytes, move |event| {
                    let wait = !waited && hold(&event);
                    sender.send(event).unwrap();
                    if wait {
                        waited = true;
                        released.recv_timeout(TIMEOUT).unwrap();
                    }
                    true
                })
                .unwrap();
            Self { release, events }
        }

        /// A search that is inside its first step.
        fn held(scans: &Scans, scan_id: u64) -> Self {
            let search = Self::start(scans, scan_id, 0, is_progress);
            let first = search.events.recv_timeout(TIMEOUT).unwrap();
            assert!(is_progress(&first), "{first:?}");
            search
        }

        /// Everything that was not received yet, up to the end of the thread.
        fn rest(&self) -> Vec<DuplicateEvent> {
            let mut received = Vec::new();
            loop {
                match self.events.recv_timeout(TIMEOUT) {
                    Ok(event) => received.push(event),
                    Err(RecvTimeoutError::Disconnected) => return received,
                    Err(RecvTimeoutError::Timeout) => panic!("the search did not end"),
                }
            }
        }

        fn release(self) -> Vec<DuplicateEvent> {
            self.release.send(()).unwrap();
            self.rest()
        }
    }

    fn search_all(scans: &Scans, scan_id: u64) -> Vec<DuplicateEvent> {
        Searching::start(scans, scan_id, 0, |_| false).rest()
    }

    fn groups(scans: &Scans, scan_id: u64) -> DuplicateReport {
        scans
            .duplicate_groups(scan_id, 0, 10)
            .unwrap()
            .expect("a search has finished")
    }

    /// An analysis on another thread that does not finish before it is released.
    struct Analysing {
        release: Sender<Vec<NodeId>>,
        answer: JoinHandle<Result<AnalysisReport, CommandError>>,
    }

    impl Analysing {
        fn start(scans: &Scans, scan_id: u64) -> Self {
            let (entered, inside) = mpsc::channel();
            let (release, released) = mpsc::channel();
            let scans = scans.clone();
            let answer = thread::spawn(move || {
                scans.results().analysis(scan_id, Vec::new(), |_, _, _| {
                    entered.send(()).unwrap();
                    Ok(Analysis {
                        projects: Vec::new(),
                        findings: Vec::new(),
                        categories: Vec::new(),
                        versions: Vec::new(),
                        low_risk: Reclaimable::Unknown,
                        reclaimable: Reclaimable::Unknown,
                        managed: released.recv_timeout(TIMEOUT).unwrap(),
                    })
                })
            });
            inside.recv_timeout(TIMEOUT).unwrap();
            Self { release, answer }
        }

        fn finish(self, managed: Vec<NodeId>) {
            self.release.send(managed).unwrap();
            // It fails if the result was replaced meanwhile, which is up to the test.
            let _ = self.answer.join().unwrap();
        }
    }

    fn folder(scans: &Scans, scan_id: u64, name: &str) -> NodeId {
        let by_name = Sort {
            key: SortKey::Name,
            descending: false,
        };
        let page = scans
            .results()
            .children(scan_id, NodeId::ROOT, by_name, None, 0, 100)
            .unwrap();
        let found = page.items.iter().find(|item| item.info.name == *name);
        found.unwrap().id
    }

    #[test]
    fn a_search_sends_progress_then_one_final_event_and_finds_a_pair() {
        let fixture = pair("dup-pair");
        let (scans, _settings) = with_settings("dup-pair-settings");
        let (_, id) = scanned(&scans, &fixture);
        assert_eq!(scans.duplicate_groups(id, 0, 10), Ok(None));

        let events = search_all(&scans, id);

        assert!(is_progress(&events[0]), "{events:?}");
        assert_eq!(events.iter().filter(|event| is_final(event)).count(), 1);
        assert_eq!(events.last(), Some(&DuplicateEvent::Finished));
        let report = groups(&scans, id);
        assert_eq!((report.group_count, report.file_count), (1, 2));
        let paths: Vec<_> = report.groups[0]
            .files
            .iter()
            .map(|file| &file.path)
            .collect();
        assert_eq!(
            paths,
            [&fixture.0.join("first"), &fixture.0.join("web-app/second")]
        );
        assert_eq!(report.store_problem, None);
    }

    #[test]
    fn files_in_a_folder_of_a_program_are_left_out() {
        let fixture = pair("dup-managed");
        fs::create_dir(fixture.0.join(".tool")).unwrap();
        write(&fixture, ".tool/third", 1, LENGTH);
        let (scans, _settings) = with_settings("dup-managed-settings");
        let (_, id) = scanned(&scans, &fixture);

        search_all(&scans, id);

        let report = groups(&scans, id);
        assert_eq!(report.file_count, 2);
        assert!(report.left_out_bytes >= LENGTH as u64, "{report:?}");
    }

    #[test]
    fn a_search_waits_for_the_analysis_that_is_running_and_uses_it() {
        let fixture = pair("dup-shared");
        let (scans, _settings) = with_settings("dup-shared-settings");
        let (_, id) = scanned(&scans, &fixture);
        let analysis = Analysing::start(&scans, id);
        let search = Searching::start(&scans, id, 0, |_| false);

        // Only this analysis says that the folder belongs to a program.
        analysis.finish(vec![folder(&scans, id, "web-app")]);

        assert_eq!(search.rest().last(), Some(&DuplicateEvent::Finished));
        assert_eq!(groups(&scans, id).group_count, 0);
    }

    #[test]
    fn a_search_can_be_cancelled_while_it_waits_for_the_analysis() {
        let fixture = pair("dup-cancel-waiting");
        let (scans, _settings) = with_settings("dup-cancel-waiting-settings");
        let (_, id) = scanned(&scans, &fixture);
        let analysis = Analysing::start(&scans, id);
        let search = Searching::start(&scans, id, 0, |_| false);

        scans.cancel_duplicates(id);

        // The analysis is still held.
        assert_eq!(search.rest(), [DuplicateEvent::Cancelled]);
        analysis.finish(Vec::new());
        assert_eq!(scans.duplicate_groups(id, 0, 10), Ok(None));
    }

    #[test]
    fn a_cancelled_search_says_so_and_leaves_the_previous_result() {
        let fixture = pair("dup-cancel");
        let (scans, _settings) = with_settings("dup-cancel-settings");
        let (_, id) = scanned(&scans, &fixture);

        let search = Searching::held(&scans, id);
        scans.cancel_duplicates(id);
        assert_eq!(search.release(), [DuplicateEvent::Cancelled]);
        assert_eq!(scans.duplicate_groups(id, 0, 10), Ok(None));

        search_all(&scans, id);
        let previous = groups(&scans, id);
        let search = Searching::held(&scans, id);
        scans.cancel_duplicates(id);
        assert_eq!(search.release(), [DuplicateEvent::Cancelled]);
        assert_eq!(groups(&scans, id), previous);
    }

    #[test]
    fn a_second_search_takes_the_place_of_the_first() {
        let fixture = pair("dup-second");
        let (scans, _settings) = with_settings("dup-second-settings");
        let (_, id) = scanned(&scans, &fixture);
        let first = Searching::held(&scans, id);

        let second = Searching::start(&scans, id, 2 * LENGTH as u64, |_| false).rest();

        assert_eq!(second.last(), Some(&DuplicateEvent::Finished));
        assert_eq!(first.release(), [DuplicateEvent::Cancelled]);
        // What the second one found, which left the pair out as too short.
        assert_eq!(groups(&scans, id).group_count, 0);
    }

    #[test]
    fn a_new_result_stops_the_search_of_the_old_one() {
        let fixture = pair("dup-replaced");
        let (scans, _settings) = with_settings("dup-replaced-settings");
        let (root, first) = scanned(&scans, &fixture);
        let running = Searching::held(&scans, first);

        let second = scan_again(&scans, root);

        assert_eq!(running.release(), [DuplicateEvent::Cancelled]);
        assert_eq!(scans.duplicate_groups(second, 0, 10), Ok(None));

        let analysis = Analysing::start(&scans, second);
        let waiting = Searching::start(&scans, second, 0, |_| false);
        scan_again(&scans, root);
        assert_eq!(waiting.rest(), [DuplicateEvent::Cancelled]);
        analysis.finish(Vec::new());
    }

    #[test]
    fn a_scan_that_gives_no_result_leaves_the_search_running() {
        let fixture = pair("dup-kept");
        let (scans, _settings) = with_settings("dup-kept-settings");
        let (root, id) = scanned(&scans, &fixture);
        let search = Searching::held(&scans, id);

        let scan = Held::start(&scans, root, false);
        scans.cancel(scan.id);
        scan.finish();

        assert_eq!(search.release().last(), Some(&DuplicateEvent::Finished));
        assert_eq!(groups(&scans, id).group_count, 1);
    }

    #[test]
    fn a_search_is_cancelled_when_its_events_cannot_be_delivered() {
        let fixture = pair("dup-undelivered");
        let (scans, _settings) = with_settings("dup-undelivered-settings");
        let (_, id) = scanned(&scans, &fixture);
        let (sender, events) = mpsc::channel();

        scans
            .find_duplicates(id, 0, move |event| {
                sender.send(event).unwrap();
                false
            })
            .unwrap();

        // Nothing is sent after the first message that could not be delivered but the last one.
        let events: Vec<_> = std::iter::from_fn(|| events.recv_timeout(TIMEOUT).ok()).collect();
        assert_eq!(events.len(), 2, "{events:?}");
        assert_eq!(events[1], DuplicateEvent::Cancelled);
        assert_eq!(scans.duplicate_groups(id, 0, 10), Ok(None));
    }

    #[test]
    fn a_panic_in_the_search_thread_is_a_failure() {
        let fixture = pair("dup-panic");
        let (scans, _settings) = with_settings("dup-panic-settings");
        let (_, id) = scanned(&scans, &fixture);
        let (sender, events) = mpsc::channel();

        scans
            .find_duplicates(id, 0, move |event| {
                assert!(!is_progress(&event), "the search panics on purpose");
                sender.send(event).is_ok()
            })
            .unwrap();

        let last = events.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(
            last,
            DuplicateEvent::Failed {
                error: stopped_unexpectedly()
            }
        );
        assert_eq!(scans.duplicate_groups(id, 0, 10), Ok(None));
    }

    #[test]
    fn settings_that_are_not_valid_fail_the_search_and_the_groups() {
        let fixture = pair("dup-broken");
        let (scans, settings) = with_settings("dup-broken-settings");
        let (_, id) = scanned(&scans, &fixture);
        search_all(&scans, id);
        fs::create_dir(settings.0.join("reclaimfs")).unwrap();
        File::create_new(settings.0.join("reclaimfs/config.toml"))
            .unwrap()
            .write_all(b"keep = 1\n")
            .unwrap();

        let events = search_all(&scans, id);

        assert!(
            matches!(
                &events[..],
                [DuplicateEvent::Failed { error }] if error.code == ErrorCode::SettingsUnreadable
            ),
            "{events:?}"
        );
        let error = scans.duplicate_groups(id, 0, 10).unwrap_err();
        assert_eq!(error.code, ErrorCode::SettingsUnreadable);
    }

    #[test]
    fn another_id_is_unknown_and_stops_nothing() {
        let fixture = pair("dup-unknown");
        let (scans, _settings) = with_settings("dup-unknown-settings");
        let (_, id) = scanned(&scans, &fixture);
        let search = Searching::held(&scans, id);

        let find = scans.find_duplicates(id + 1, 0, |_| panic!("no event follows"));
        assert_eq!(find.unwrap_err().code, ErrorCode::UnknownScan);
        let asked = scans.duplicate_groups(id + 1, 0, 10);
        assert_eq!(asked.unwrap_err().code, ErrorCode::UnknownScan);
        scans.cancel_duplicates(id + 1);

        assert_eq!(search.release().last(), Some(&DuplicateEvent::Finished));
    }

    #[test]
    fn a_folder_that_is_kept_counts_in_the_next_answer() {
        let fixture = pair("dup-keep");
        let (scans, _settings) = with_settings("dup-keep-settings");
        let (_, id) = scanned(&scans, &fixture);
        search_all(&scans, id);
        let protected = || {
            let report = groups(&scans, id);
            let files = &report.groups[0].files;
            files
                .iter()
                .map(|file| file.protected.is_some())
                .collect::<Vec<_>>()
        };
        assert_eq!(protected(), [false, false]);

        scans
            .keep_folder(id, folder(&scans, id, "web-app"))
            .unwrap();

        assert_eq!(protected(), [false, true]);
    }

    #[test]
    fn groups_come_in_pages_and_a_group_lists_at_most_100_files() {
        let fixture = pair("dup-pages");
        for index in 0..=MAX_FILES {
            write(&fixture, &format!("web-app/{index}"), 2, 70_000);
        }
        let (scans, _settings) = with_settings("dup-pages-settings");
        let (_, id) = scanned(&scans, &fixture);
        search_all(&scans, id);
        let page = |offset, limit| {
            let report = scans.duplicate_groups(id, offset, limit).unwrap().unwrap();
            assert_eq!(report.group_count, 2);
            let lengths = report.groups.iter().map(|group| group.apparent_bytes);
            lengths.collect::<Vec<_>>()
        };

        // The 101 copies free more than the one of the pair.
        assert_eq!(page(0, usize::MAX), [70_000, LENGTH as u64]);
        assert_eq!(page(1, 1), [LENGTH as u64]);
        assert_eq!(page(2, 1), [0_u64; 0]);
        let first = &groups(&scans, id).groups[0];
        assert_eq!((first.file_count, first.files.len()), (101, 100));
    }

    #[test]
    fn without_a_database_there_is_a_result_and_the_reason() {
        let fixture = pair("dup-no-store");
        // It has no place for the database.
        let scans = Scans::default();
        let (_, id) = scanned(&scans, &fixture);

        let events = search_all(&scans, id);

        assert_eq!(events.last(), Some(&DuplicateEvent::Finished));
        let report = groups(&scans, id);
        assert_eq!(report.group_count, 1);
        assert_eq!(
            report.store_problem.as_deref(),
            Some("could not find the home directory")
        );
    }

    #[test]
    fn a_database_that_cannot_be_opened_is_no_reason_to_stop() {
        let fixture = pair("dup-bad-store");
        let (scans, settings) = with_settings("dup-bad-store-settings");
        fs::create_dir(settings.0.join("reclaimfs.db")).unwrap();
        let (_, id) = scanned(&scans, &fixture);

        let events = search_all(&scans, id);

        assert_eq!(events.last(), Some(&DuplicateEvent::Finished));
        let report = groups(&scans, id);
        assert_eq!(report.group_count, 1);
        let problem = report.store_problem.unwrap();
        assert!(problem.contains("is a link or not a file"), "{problem}");
    }

    #[test]
    fn a_search_holds_no_replaced_scan_and_its_result_goes_with_the_scan() {
        let fixture = pair("dup-memory");
        let (scans, _settings) = with_settings("dup-memory-settings");
        let (root, id) = scanned(&scans, &fixture);
        let scan = Arc::downgrade(&scans.results().scan(id).unwrap());
        // Held at the last event: the thread still runs.
        let search = Searching::start(&scans, id, 0, is_final);
        while !is_final(&search.events.recv_timeout(TIMEOUT).unwrap()) {}
        let kept = scans.results().found(id).unwrap().unwrap();
        let found: Weak<Found> = Arc::downgrade(&kept.1);
        drop(kept);

        scan_again(&scans, root);

        assert!(scan.upgrade().is_none());
        assert!(found.upgrade().is_none());
        search.release();
    }

    #[test]
    fn an_event_serializes_to_the_documented_json() {
        let cases = [
            (DuplicateEvent::Finished, json!({ "type": "finished" })),
            (DuplicateEvent::Cancelled, json!({ "type": "cancelled" })),
            (
                DuplicateEvent::Failed {
                    error: stopped_unexpectedly(),
                },
                json!({
                    "type": "failed",
                    "error": { "code": "scan_failed", "message": "the search stopped unexpectedly" },
                }),
            ),
        ];
        for (event, expected) in cases {
            assert_eq!(serde_json::to_value(event).unwrap(), expected);
        }
    }
}
