//! The earlier scans of a folder, and what has changed since.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

use reclaimfs_core::scan::Scan;
use reclaimfs_core::snapshots::{self, Comparison, Since, Snapshot, SnapshotError, SnapshotId};
use reclaimfs_core::store::Store;
use reclaimfs_core::tree::{Kind, NodeId, NodeRef};
use serde::Serialize;

use crate::error::{CommandError, ErrorCode};
use crate::scans::{ScanRoot, Scans};

/// The most folders that are listed as scanned before.
const LISTED_FOLDERS: usize = 10;

/// The scans that a result can be compared with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct History {
    /// Whether the settings say that finished scans are saved.
    pub(crate) enabled: bool,
    /// The snapshot of the result itself. `None` if it was not saved.
    pub(crate) current: Option<SnapshotId>,
    /// Every snapshot that the result can be compared with, newest first, with its own among them.
    pub(crate) snapshots: Vec<Snapshot>,
    /// Why the result could not be saved or the earlier ones not be read, for display only.
    pub(crate) problem: Option<String>,
}

/// Two snapshots compared, and where to find what the comparison names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct ComparisonReport {
    #[serde(flatten)]
    pub(crate) comparison: Comparison,
    /// The places of `grown` in the result, in the same order. `None` for what is not in it.
    pub(crate) grown_places: Vec<Option<Place>>,
    /// The same for `shrunk`.
    pub(crate) shrunk_places: Vec<Option<Place>>,
    /// The same for the files in `newFiles`.
    pub(crate) new_places: Vec<Option<Place>>,
    /// The same for the present paths in `movedFiles`.
    pub(crate) moved_places: Vec<Option<Place>>,
    /// The same for `growingLogs`.
    pub(crate) log_places: Vec<Option<Place>>,
}

/// Where an entry is in the result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct Place {
    pub(crate) id: NodeId,
    /// The folder that holds it. For the scanned folder this is the folder itself.
    pub(crate) directory: NodeId,
}

/// A folder that was scanned before, with what the last scan of it found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScannedFolder {
    /// To scan it again.
    pub(crate) root: ScanRoot,
    /// Its newest snapshot.
    pub(crate) snapshot: Snapshot,
}

impl Scans {
    /// Saves a finished scan, unless the settings say otherwise. `ended_at` is in Unix seconds.
    pub(super) fn save(
        &self,
        scan: &Scan,
        ended_at: i64,
    ) -> Result<Option<SnapshotId>, CommandError> {
        if !self.settings.load()?.saves_snapshots() {
            return Ok(None);
        }
        let mut store = self.open_store()?;
        Ok(Some(snapshots::save(&mut store, scan, ended_at)?))
    }

    fn open_store(&self) -> Result<Store, CommandError> {
        let path = self.store.as_deref().ok_or_else(|| {
            CommandError::new(
                ErrorCode::HistoryUnavailable,
                "could not find the home directory",
            )
        })?;
        Ok(Store::open(path)?)
    }

    /// The same for reading: `None` if there is no database yet, so that looking creates none.
    fn open_existing_store(&self) -> Result<Option<Store>, CommandError> {
        let is_missing = |path: &Path| {
            fs::symlink_metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
        };
        if self.store.as_deref().is_some_and(is_missing) {
            return Ok(None);
        }
        self.open_store().map(Some)
    }

    /// The scans that a result can be compared with. This blocks until the result is saved.
    pub(crate) fn history(&self, scan_id: u64) -> Result<History, CommandError> {
        let (scan, saved) = self.results.saved(scan_id)?;
        let enabled = self.settings.load()?.saves_snapshots();
        let (current, problem) = match saved {
            Ok(current) => (current, None),
            Err(error) => (None, Some(error.message)),
        };
        let read = self.open_existing_store().and_then(|store| {
            let known = store.map(|store| snapshots::of_scan(&store, &scan));
            Ok(known.transpose()?.unwrap_or_default())
        });
        let (snapshots, unreadable) = match read {
            Ok(snapshots) => (snapshots, None),
            Err(error) => (Vec::new(), Some(error.message)),
        };
        // It can have been removed since it was saved.
        let current = current.filter(|&id| snapshots.iter().any(|known| known.id == id));
        Ok(History {
            enabled,
            current,
            snapshots,
            problem: problem.or(unreadable),
        })
    }

    /// Compares two snapshots of the folder of the result and says where in the result their differences are.
    pub(crate) fn compare(
        &self,
        scan_id: u64,
        a: SnapshotId,
        b: SnapshotId,
    ) -> Result<ComparisonReport, CommandError> {
        let scan = self.results.scan(scan_id)?;
        let store = self.open_store()?;
        let series = snapshots::of_scan(&store, &scan)?;
        if let Some(id) = [a, b]
            .into_iter()
            .find(|&id| !series.iter().any(|known| known.id == id))
        {
            return Err(SnapshotError::OtherSeries(id).into());
        }
        let comparison = snapshots::compare(&store, a, b)?;
        // Something of another kind at the same path is not what the comparison names.
        let place = |path: &Path, kind: Kind| {
            let node = scan.tree.find(path).filter(|node| node.kind() == kind)?;
            Some(Place {
                id: node.id(),
                directory: node.parent().map_or(NodeId::ROOT, NodeRef::id),
            })
        };
        Ok(ComparisonReport {
            grown_places: (comparison.grown.iter())
                .map(|it| place(&it.path, it.kind))
                .collect(),
            shrunk_places: (comparison.shrunk.iter())
                .map(|it| place(&it.path, it.kind))
                .collect(),
            new_places: (comparison.new_files.files.iter())
                .map(|it| place(&it.path, Kind::File))
                .collect(),
            moved_places: (comparison.moved_files.iter())
                .map(|it| place(&it.to, Kind::File))
                .collect(),
            log_places: (comparison.growing_logs.iter())
                .map(|it| place(&it.path, Kind::File))
                .collect(),
            comparison,
        })
    }

    /// The snapshot that a result is compared with, next to it. It is read once, and stays usable when
    /// it is removed, until another one is asked for.
    pub(crate) fn since(
        &self,
        scan_id: u64,
        snapshot: Option<SnapshotId>,
    ) -> Result<Option<Arc<Since>>, CommandError> {
        snapshot
            .map(|snapshot| {
                self.results.since(scan_id, snapshot, |scan| {
                    Ok(Since::new(&self.open_store()?, snapshot, scan)?)
                })
            })
            .transpose()
    }

    /// Keeps a snapshot until somebody removes it, or lets it be thinned out again.
    pub(crate) fn pin_snapshot(
        &self,
        scan_id: u64,
        snapshot: SnapshotId,
        pinned: bool,
    ) -> Result<History, CommandError> {
        snapshots::set_pinned(&mut self.open_store()?, snapshot, pinned)?;
        self.history(scan_id)
    }

    /// Forgets a snapshot.
    pub(crate) fn remove_snapshot(
        &self,
        scan_id: u64,
        snapshot: SnapshotId,
    ) -> Result<History, CommandError> {
        snapshots::remove(&mut self.open_store()?, snapshot)?;
        self.history(scan_id)
    }

    /// The folders that were scanned before, the last one first. Empty if that cannot be read,
    /// because the overview has to open for everybody. The history of a scan says what is wrong.
    pub(crate) fn scanned_folders(&self) -> Vec<ScannedFolder> {
        let newest = match self.open_existing_store() {
            Ok(Some(store)) => snapshots::newest_of_each(&store).unwrap_or_default(),
            _ => Vec::new(),
        };
        newest
            .into_iter()
            // A disk heading must never be registered as a folder to rescan.
            .filter(|snapshot| snapshot.root.is_absolute())
            .take(LISTED_FOLDERS)
            .map(|snapshot| ScannedFolder {
                root: self.add_root(snapshot.root.clone()),
                snapshot,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs::File;
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::thread;
    use std::time::Duration;

    use reclaimfs_core::explore::{DirectoryPage, Sort, SortKey};
    use reclaimfs_core::snapshots::Change;

    use super::super::tests::{Fixture, TIMEOUT, scan_all, with_settings};
    use super::super::{ScanEvent, Scans};
    use super::*;

    /// Long enough to see that something is waiting.
    const A_MOMENT: Duration = Duration::from_millis(100);
    const MIB: usize = 1024 * 1024;
    const BY_NAME: Sort = Sort {
        key: SortKey::Name,
        descending: false,
    };

    fn write(path: PathBuf, bytes: usize) {
        File::create_new(path)
            .unwrap()
            .write_all(&vec![1; bytes])
            .unwrap();
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "removes what this test created in its fixture"
    )]
    fn remove(path: PathBuf) {
        if path.is_dir() {
            std::fs::remove_dir_all(path).unwrap();
        } else {
            std::fs::remove_file(path).unwrap();
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "moves what this test created in its fixture"
    )]
    fn rename(from: PathBuf, to: PathBuf) {
        std::fs::rename(from, to).unwrap();
    }

    fn scan_again(scans: &Scans, root: usize) -> u64 {
        match scan_all(scans, root).last() {
            Some(ScanEvent::Finished { scan_id, .. }) => *scan_id,
            other => panic!("expected a report, got {other:?}"),
        }
    }

    /// Scans the fixture and returns the root id and the scan id.
    fn scanned(scans: &Scans, fixture: &Fixture) -> (usize, u64) {
        let root = scans.add_root(fixture.0.clone()).id;
        (root, scan_again(scans, root))
    }

    fn current(scans: &Scans, scan_id: u64) -> SnapshotId {
        scans.history(scan_id).unwrap().current.unwrap()
    }

    fn page(scans: &Scans, scan_id: u64, since: Option<SnapshotId>) -> DirectoryPage {
        let since = scans.since(scan_id, since).unwrap();
        scans
            .results()
            .children(scan_id, NodeId::ROOT, BY_NAME, since.as_ref(), 0, 100)
            .unwrap()
    }

    fn change_of(page: &DirectoryPage, name: &str) -> Option<Change> {
        let item = page.items.iter().find(|item| item.info.name == name);
        item.unwrap().change
    }

    #[test]
    fn a_result_is_announced_before_it_is_saved_and_the_history_waits_for_that() {
        let fixture = Fixture::new("save-order");
        let (scans, _settings) = with_settings("save-order-settings");
        let database = scans.store.clone().unwrap();
        let root = scans.add_root(fixture.0.clone()).id;
        let (sender, histories) = mpsc::channel();
        let (saw, seen) = mpsc::channel();
        let asking = scans.clone();

        scans
            .start(root, move |event| {
                if let ScanEvent::Finished { scan_id, .. } = event {
                    let saved_before = database.exists();
                    let (asking, sender) = (asking.clone(), sender.clone());
                    thread::spawn(move || sender.send(asking.history(scan_id)));
                    saw.send(saved_before).unwrap();
                    // The scan thread is busy here, so nothing is saved yet.
                    thread::sleep(A_MOMENT);
                }
                true
            })
            .unwrap();

        assert!(
            !seen.recv_timeout(TIMEOUT).unwrap(),
            "saved before the event"
        );
        assert_eq!(
            histories.recv_timeout(A_MOMENT / 2),
            Err(RecvTimeoutError::Timeout),
        );
        let history = histories.recv_timeout(TIMEOUT).unwrap().unwrap();
        assert_eq!(history.snapshots.len(), 1);
        assert_eq!(history.current, Some(history.snapshots[0].id));
        assert_eq!(history.problem, None);
    }

    #[test]
    fn a_newer_scan_ends_the_wait_for_the_old_one_and_both_are_saved() {
        let fixture = Fixture::new("save-twice");
        let (scans, _settings) = with_settings("save-twice-settings");
        let root = scans.add_root(fixture.0.clone()).id;
        let (announced, first) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let (ended, end) = mpsc::channel::<()>();

        scans
            .start(root, move |event| {
                let _ended_with_the_thread = &ended;
                if let ScanEvent::Finished { scan_id, .. } = event {
                    announced.send(scan_id).unwrap();
                    released.recv_timeout(TIMEOUT).unwrap();
                }
                true
            })
            .unwrap();
        let first = first.recv_timeout(TIMEOUT).unwrap();
        let (sender, histories) = mpsc::channel();
        let asking = scans.clone();
        thread::spawn(move || sender.send(asking.history(first)));
        assert_eq!(
            histories.recv_timeout(A_MOMENT),
            Err(RecvTimeoutError::Timeout),
        );

        // The first one has not been saved yet.
        let second = scan_again(&scans, root);
        let answer = histories.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(answer.unwrap_err().code, ErrorCode::UnknownScan);

        release.send(()).unwrap();
        assert_eq!(
            end.recv_timeout(TIMEOUT),
            Err(RecvTimeoutError::Disconnected)
        );
        let history = scans.history(second).unwrap();
        assert_eq!(history.snapshots.len(), 2);
        assert!(history.current.is_some());
        assert_eq!(history.problem, None);
    }

    #[test]
    fn a_panic_before_the_result_is_saved_ends_the_wait_with_a_problem() {
        let fixture = Fixture::new("save-panic");
        let (scans, _settings) = with_settings("save-panic-settings");
        let root = scans.add_root(fixture.0.clone()).id;
        let (announced, id) = mpsc::channel();
        scans
            .start(root, move |event| {
                if let ScanEvent::Finished { scan_id, .. } = event {
                    announced.send(scan_id).unwrap();
                    panic!("the scan thread panics on purpose");
                }
                true
            })
            .unwrap();

        let history = scans.history(id.recv_timeout(TIMEOUT).unwrap()).unwrap();

        assert_eq!(history.current, None);
        assert_eq!(
            history.problem.as_deref(),
            Some("saving this scan stopped unexpectedly")
        );
    }

    #[test]
    fn with_saving_off_nothing_is_saved_and_earlier_scans_are_still_listed() {
        let fixture = Fixture::new("off");
        let (scans, _settings) = with_settings("off-settings");
        let turn = |on| {
            scans
                .settings()
                .change(|file| file.save_snapshots(on))
                .unwrap();
        };
        turn(false);
        let (root, id) = scanned(&scans, &fixture);
        let history = scans.history(id).unwrap();
        assert!(!history.enabled);
        assert_eq!((history.current, history.problem), (None, None));
        assert_eq!(history.snapshots, []);
        assert!(!scans.store.as_deref().unwrap().exists());

        turn(true);
        let saved = current(&scans, scan_again(&scans, root));
        turn(false);
        let history = scans.history(scan_again(&scans, root)).unwrap();
        assert_eq!((history.enabled, history.current), (false, None));
        let listed: Vec<_> = history.snapshots.iter().map(|it| it.id).collect();
        assert_eq!(listed, [saved]);
    }

    #[test]
    fn a_database_that_cannot_be_used_is_a_problem_and_the_result_works() {
        let fixture = Fixture::new("unusable");
        let (scans, _settings) = with_settings("unusable-settings");
        let database = scans.store.clone().unwrap();
        write(database.clone(), 200);

        let (_, id) = scanned(&scans, &fixture);
        let history = scans.history(id).unwrap();

        assert_eq!((history.current, history.snapshots.len()), (None, 0));
        let problem = history.problem.unwrap();
        assert!(problem.contains("is not a database"), "{problem}");
        assert_eq!(page(&scans, id, None).total, 2);
        assert_eq!(scans.scanned_folders(), []);
        assert_eq!(std::fs::read(database).unwrap(), vec![1; 200]);
    }

    #[test]
    fn a_comparison_says_where_in_the_result_its_differences_are() {
        let fixture = Fixture::new("places");
        let (scans, _settings) = with_settings("places-settings");
        // Not valid as text.
        let grows = fixture.0.join(OsStr::from_bytes(b"caf\xE9"));
        std::fs::create_dir(&grows).unwrap();
        write(grows.join("data"), 2 * MIB);
        std::fs::create_dir(fixture.0.join("ml-lab")).unwrap();
        write(fixture.0.join("ml-lab/data"), 8 * MIB);
        std::fs::create_dir(fixture.0.join("cli-tool")).unwrap();
        write(fixture.0.join("cli-tool/data"), 12 * MIB);
        write(fixture.0.join("before.img"), 17 * MIB);
        write(fixture.0.join("old.img"), 17 * MIB);
        let (root, first) = scanned(&scans, &fixture);
        let before = current(&scans, first);

        write(grows.join("more"), 5 * MIB);
        remove(fixture.0.join("ml-lab"));
        remove(fixture.0.join("cli-tool/data"));
        write(fixture.0.join("cli-tool/data"), 2 * MIB);
        rename(
            fixture.0.join("before.img"),
            fixture.0.join("web-app/after.img"),
        );
        // A folder is not the file that had its name.
        remove(fixture.0.join("old.img"));
        std::fs::create_dir(fixture.0.join("old.img")).unwrap();
        write(fixture.0.join("web-app/new.img"), 18 * MIB);
        let second = scan_again(&scans, root);
        let after = current(&scans, second);

        let report = scans.compare(second, after, before).unwrap();

        let tree = &scans.results().scan(second).unwrap().tree;
        let place = |path: &Path| {
            tree.find(path).map(|node| Place {
                id: node.id(),
                directory: node.parent().map_or(NodeId::ROOT, NodeRef::id),
            })
        };
        let comparison = &report.comparison;
        assert_eq!(comparison.before.id, before);
        let paths: Vec<_> = comparison.grown.iter().map(|it| &it.path).collect();
        assert!(paths.contains(&&grows), "{paths:?}");
        for (growth, found) in comparison.grown.iter().zip(&report.grown_places) {
            assert_eq!(*found, place(&growth.path), "{growth:?}");
            assert!(found.is_some(), "{growth:?}");
        }
        let shrunk: Vec<_> = (comparison.shrunk.iter())
            .zip(&report.shrunk_places)
            .map(|(growth, found)| (growth.path.clone(), *found))
            .collect();
        let gone = fixture.0.join("ml-lab");
        let smaller = fixture.0.join("cli-tool");
        assert!(shrunk.contains(&(gone, None)), "{shrunk:?}");
        assert!(
            shrunk.contains(&(smaller.clone(), place(&smaller))),
            "{shrunk:?}"
        );
        let replaced = fixture.0.join("old.img");
        assert!(shrunk.contains(&(replaced, None)), "{shrunk:?}");

        let places = |paths: Vec<&PathBuf>| -> Vec<_> {
            paths.into_iter().map(|path| place(path)).collect()
        };
        let new = &comparison.new_files.files;
        assert!(new.iter().any(|it| it.path.ends_with("web-app/new.img")));
        assert_eq!(
            report.new_places,
            places(new.iter().map(|it| &it.path).collect())
        );
        let moved = comparison.moved_files.iter().map(|it| &it.to).collect();
        assert_eq!(report.moved_places, places(moved));
        let logs = comparison.growing_logs.iter().map(|it| &it.path).collect();
        assert_eq!(report.log_places, places(logs));
    }

    #[test]
    fn only_earlier_scans_of_the_same_folder_can_be_compared() {
        let fixture = Fixture::new("compare-ids");
        let other = Fixture::new("compare-ids-other");
        let (scans, _settings) = with_settings("compare-ids-settings");
        let other_root = scans.add_root(other.0.clone()).id;
        let elsewhere = [
            current(&scans, scan_again(&scans, other_root)),
            current(&scans, scan_again(&scans, other_root)),
        ];
        let (root, first) = scanned(&scans, &fixture);
        let removed = current(&scans, first);
        let id = scan_again(&scans, root);
        let own = current(&scans, id);
        scans.remove_snapshot(id, removed).unwrap();

        for (a, b) in [
            (elsewhere[0], elsewhere[1]),
            (elsewhere[0], own),
            (own, removed),
        ] {
            let error = scans.compare(id, a, b).unwrap_err();
            assert_eq!(error.code, ErrorCode::UnknownSnapshot, "{a} {b}");
        }
        for snapshot in [elsewhere[0], removed] {
            let error = scans.since(id, Some(snapshot)).unwrap_err();
            assert_eq!(error.code, ErrorCode::UnknownSnapshot, "{snapshot}");
        }
    }

    #[test]
    fn a_page_shows_the_changes_since_the_scan_that_was_asked_for() {
        let fixture = Fixture::new("since-page");
        let (scans, _settings) = with_settings("since-page-settings");
        let (root, first) = scanned(&scans, &fixture);
        let empty = current(&scans, first);
        write(fixture.0.join("web-app/bundle"), 2 * MIB);
        let second = current(&scans, scan_again(&scans, root));
        let id = scan_again(&scans, root);

        // The order by name is sorted once and used for all three.
        assert_eq!(change_of(&page(&scans, id, None), "web-app"), None);
        assert_eq!(
            change_of(&page(&scans, id, Some(empty)), "web-app"),
            Some(Change::New)
        );
        let unchanged = change_of(&page(&scans, id, Some(second)), "web-app");
        assert!(
            matches!(unchanged, Some(Change::Known { bytes: 0, .. })),
            "{unchanged:?}"
        );
    }

    #[test]
    fn an_earlier_scan_is_read_once_also_by_two_who_ask_together() {
        let fixture = Fixture::new("since-once");
        let (scans, _settings) = with_settings("since-once-settings");
        let (_, id) = scanned(&scans, &fixture);
        let snapshot = current(&scans, id);
        let database = scans.store.clone().unwrap();
        let (entered, inside) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();

        let first = thread::spawn({
            let scans = scans.clone();
            move || {
                scans.results().since(id, snapshot, |scan| {
                    entered.send(()).unwrap();
                    released.recv_timeout(TIMEOUT).unwrap();
                    Ok(Since::new(&Store::open(&database)?, snapshot, scan)?)
                })
            }
        });
        inside.recv_timeout(TIMEOUT).unwrap();
        let (sender, answers) = mpsc::channel();
        let asking = scans.clone();
        thread::spawn(move || {
            let again = |_: &Scan| panic!("read twice");
            sender.send(asking.results().since(id, snapshot, again))
        });
        assert!(answers.recv_timeout(A_MOMENT).is_err());
        // Other questions do not wait for the reading.
        assert_eq!(page(&scans, id, None).total, 2);

        release.send(()).unwrap();
        let first = first.join().unwrap().unwrap();
        let second = answers.recv_timeout(TIMEOUT).unwrap().unwrap();
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn a_reading_that_failed_is_tried_again() {
        let fixture = Fixture::new("since-failed");
        let (scans, _settings) = with_settings("since-failed-settings");
        let (_, id) = scanned(&scans, &fixture);
        let snapshot = current(&scans, id);

        let failed = scans.results().since(id, snapshot, |_| {
            Err(CommandError::new(ErrorCode::HistoryUnavailable, "busy"))
        });

        assert_eq!(failed.unwrap_err().code, ErrorCode::HistoryUnavailable);
        assert!(scans.since(id, Some(snapshot)).unwrap().is_some());
    }

    #[test]
    fn a_removed_scan_stays_usable_until_another_one_is_asked_for() {
        let fixture = Fixture::new("since-removed");
        let (scans, _settings) = with_settings("since-removed-settings");
        let (root, first) = scanned(&scans, &fixture);
        let old = current(&scans, first);
        let id = scan_again(&scans, root);
        let own = current(&scans, id);
        assert!(scans.since(id, Some(old)).unwrap().is_some());

        scans.remove_snapshot(id, old).unwrap();

        assert!(scans.since(id, Some(old)).unwrap().is_some());
        assert!(scans.since(id, Some(own)).unwrap().is_some());
        let error = scans.since(id, Some(old)).unwrap_err();
        assert_eq!(error.code, ErrorCode::UnknownSnapshot);
    }

    #[test]
    fn pinning_and_removing_return_the_history() {
        let fixture = Fixture::new("pin");
        let (scans, _settings) = with_settings("pin-settings");
        let (root, first) = scanned(&scans, &fixture);
        let old = current(&scans, first);
        let id = scan_again(&scans, root);
        let own = current(&scans, id);

        let history = scans.pin_snapshot(id, old, true).unwrap();
        let pinned: Vec<_> = history
            .snapshots
            .iter()
            .map(|it| (it.id, it.pinned))
            .collect();
        assert_eq!(pinned, [(own, false), (old, true)]);

        let history = scans.remove_snapshot(id, own).unwrap();
        assert_eq!(history.current, None);
        assert_eq!(history.snapshots.len(), 1);
        assert_eq!(scans.history(id).unwrap(), history);

        let error = scans.remove_snapshot(id, own).unwrap_err();
        assert_eq!(error.code, ErrorCode::UnknownSnapshot);
    }

    #[test]
    fn scanned_folders_keep_their_ids_also_when_they_are_gone() {
        let fixture = Fixture::new("folders");
        let gone = Fixture::new("folders-gone");
        let (scans, _settings) = with_settings("folders-settings");
        let gone_root = scans.add_root(gone.0.clone()).id;
        scan_again(&scans, gone_root);
        let (root, id) = scanned(&scans, &fixture);
        // Waits until it is saved.
        current(&scans, id);
        let gone_path = gone.0.clone();
        drop(gone);

        let listed = scans.scanned_folders();

        let ids: Vec<_> = listed.iter().map(|folder| folder.root.id).collect();
        assert_eq!(ids, [root, gone_root]);
        assert_eq!(listed[1].snapshot.root, gone_path);
        assert_eq!(scans.scanned_folders(), listed);
        assert_eq!(scans.add_root(fixture.0.clone()).id, root);
        let events = scan_all(&scans, gone_root);
        assert!(
            matches!(&events[..], [ScanEvent::Failed { error }] if error.code == ErrorCode::RootUnavailable),
            "{events:?}"
        );
    }

    #[test]
    fn at_most_10_scanned_folders_are_listed_the_last_one_first() {
        let fixture = Fixture::new("many-folders");
        let (scans, _settings) = with_settings("many-folders-settings");
        for number in 0..11 {
            let path = fixture.0.join(format!("project-{number}"));
            std::fs::create_dir(&path).unwrap();
            let root = scans.add_root(path).id;
            current(&scans, scan_again(&scans, root));
        }

        let listed = scans.scanned_folders();

        assert_eq!(listed.len(), 10);
        assert_eq!(listed[0].snapshot.root, fixture.0.join("project-10"));
    }

    #[test]
    fn without_a_database_no_folder_is_listed_and_none_is_created() {
        assert_eq!(Scans::default().scanned_folders(), []);
        let (scans, settings) = with_settings("no-database-settings");
        assert_eq!(scans.scanned_folders(), []);
        assert!(!settings.0.join("reclaimfs.db").exists());
    }
}
