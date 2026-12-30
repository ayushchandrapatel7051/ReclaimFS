//! The result of the last finished scan, and the questions that the UI asks about it.
//!
//! A tree can have millions of entries, so the lock is held only to look something up or to store it.
//! Sorting, searching and dropping happen outside it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use reclaimfs_core::detect::{Analysis, Cancelled};
use reclaimfs_core::explore::{self, DirectoryPage, LargeFiles, Listing, Sort, SortKey, Tile};
use reclaimfs_core::scan::{CancelToken, Scan};
use reclaimfs_core::snapshots::{Since, SnapshotId};
use reclaimfs_core::tree::{Kind, NodeId, NodeRef};

use crate::error::{CommandError, ErrorCode};
use crate::scans::analysis::{AnalysisReport, Computation};
use crate::scans::duplicates::{Found, Search};

/// The most entries in one page, whatever the UI asks for.
const MAX_PAGE_ENTRIES: usize = 1000;

/// The most large files in one answer, whatever the UI asks for.
const MAX_LARGE_FILES: usize = 1000;

/// How many sorted directories are kept, so that scrolling through one does not sort it again.
const KEPT_LISTINGS: usize = 4;

/// Holds one result. A newer one replaces it.
#[derive(Debug, Default)]
pub(crate) struct Results(Mutex<Option<Kept>>);

#[derive(Debug)]
struct Kept {
    scan_id: u64,
    scan: Arc<Scan>,
    /// The most recently used last. They are part of this, so that they go when the scan goes.
    listings: Vec<(ListingKey, Arc<Listing>)>,
    /// The latest analysis, finished or running.
    analysis: Option<Arc<Computation>>,
    /// Stops every analysis of this result.
    cancel: CancelToken,
    /// The search for duplicates that is running.
    search: Option<Arc<Search>>,
    /// What the last search that finished has found.
    found: Option<Arc<Found>>,
    /// Set once the result is saved, which is after it can be asked about.
    saved: Arc<OnceLock<Saved>>,
    /// The snapshot that the result is compared with, being read or read.
    since: Option<(SnapshotId, Arc<SinceCell>)>,
}

/// The snapshot that the result was saved as, or why it could not be saved. `None` if the settings say
/// that scans are not saved.
pub(super) type Saved = Result<Option<SnapshotId>, CommandError>;

/// Filled by the first who asks. The others wait for it.
type SinceCell = OnceLock<Result<Arc<Since>, CommandError>>;

/// A kept result that still has to be saved. Dropping it without an end, as a panic does, ends the
/// wait for it with a failure.
pub(super) struct Unsaved {
    pub(super) scan: Arc<Scan>,
    saved: Arc<OnceLock<Saved>>,
}

impl Unsaved {
    /// Does nothing to the answers of a result that was replaced meanwhile.
    pub(super) fn end(self, saved: Saved) {
        let _ = self.saved.set(saved);
    }
}

impl Drop for Unsaved {
    fn drop(&mut self) {
        // Does nothing after `end`.
        let _ = self.saved.set(Err(CommandError::new(
            ErrorCode::HistoryUnavailable,
            "saving this scan stopped unexpectedly",
        )));
    }
}

/// The order depends on the snapshot only if it is by change.
type ListingKey = (NodeId, Sort, Option<SnapshotId>);

/// A result and what a search has found in it.
type Searched = (Arc<Scan>, Arc<Found>);

impl Results {
    fn lock(&self) -> MutexGuard<'_, Option<Kept>> {
        // Every change leaves the data usable, so a panic cannot leave it half done.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Replaces the kept result.
    pub(super) fn keep(&self, scan_id: u64, scan: Scan) -> Unsaved {
        let unsaved = Unsaved {
            scan: Arc::new(scan),
            saved: Arc::default(),
        };
        let kept = Kept {
            scan_id,
            scan: Arc::clone(&unsaved.scan),
            listings: Vec::new(),
            analysis: None,
            cancel: CancelToken::default(),
            search: None,
            found: None,
            saved: Arc::clone(&unsaved.saved),
            since: None,
        };
        let replaced = self.lock().replace(kept);
        if let Some(replaced) = &replaced {
            // Nobody can use what its analysis would find.
            replaced.cancel.cancel();
            // Nobody waits for the saving of a result that they can no longer ask about.
            let _ = replaced.saved.set(Err(unknown_scan()));
            if let Some(search) = &replaced.search {
                search.stop();
            }
        }
        // A statement of its own, so that the lock is released before the old tree is dropped.
        drop(replaced);
        unsaved
    }

    /// Whether the result of this scan is still the kept one.
    pub(crate) fn is_kept(&self, scan_id: u64) -> bool {
        self.lock()
            .as_ref()
            .is_some_and(|kept| kept.scan_id == scan_id)
    }

    /// One page of the contents of a directory, compared with a snapshot if there is one.
    pub(crate) fn children(
        &self,
        scan_id: u64,
        directory: NodeId,
        sort: Sort,
        since: Option<&Arc<Since>>,
        offset: usize,
        limit: usize,
    ) -> Result<DirectoryPage, CommandError> {
        let (scan, listing) = self.listing(scan_id, directory, sort, since)?;
        let limit = limit.min(MAX_PAGE_ENTRIES);
        Ok(listing.page(&scan, since.map(Arc::as_ref), offset, limit))
    }

    /// The position of an entry among the sorted contents of a directory. `None` if it is not
    /// directly in it.
    pub(crate) fn position(
        &self,
        scan_id: u64,
        directory: NodeId,
        sort: Sort,
        since: Option<&Arc<Since>>,
        child: NodeId,
    ) -> Result<Option<usize>, CommandError> {
        let (_, listing) = self.listing(scan_id, directory, sort, since)?;
        Ok(listing.position(child))
    }

    /// What a map of a directory shows.
    pub(crate) fn treemap(
        &self,
        scan_id: u64,
        directory: NodeId,
        since: Option<&Arc<Since>>,
    ) -> Result<Vec<Tile>, CommandError> {
        let scan = self.scan(scan_id)?;
        explore::treemap(&scan, directory, since.map(Arc::as_ref)).ok_or_else(unknown_directory)
    }

    /// The files that use at least `min_bytes`.
    pub(crate) fn large_files(
        &self,
        scan_id: u64,
        min_bytes: u64,
        limit: usize,
    ) -> Result<LargeFiles, CommandError> {
        let scan = self.scan(scan_id)?;
        let limit = limit.min(MAX_LARGE_FILES);
        Ok(explore::large_files(&scan, min_bytes, limit))
    }

    /// The analysis of the result. It is computed once, also for callers that ask while it is being
    /// computed, and again when `keep` is not what the stored one was made with.
    pub(super) fn analysis(
        &self,
        scan_id: u64,
        keep: Vec<PathBuf>,
        compute: impl FnOnce(&Scan, &[PathBuf], &CancelToken) -> Result<Analysis, Cancelled>,
    ) -> Result<AnalysisReport, CommandError> {
        let (scan, computation) = self.computation(scan_id, keep)?;
        let outcome = computation.answer(|keep, cancel| compute(&scan, keep, cancel));
        if computation.is_cancelled() {
            return Err(unknown_scan());
        }
        if outcome.is_err() {
            self.forget(&computation);
        }
        outcome
    }

    /// The stored analysis if it was made with these folders, else a new one that takes its place.
    pub(super) fn computation(
        &self,
        scan_id: u64,
        keep: Vec<PathBuf>,
    ) -> Result<(Arc<Scan>, Arc<Computation>), CommandError> {
        let mut guard = self.lock();
        let Some(kept) = guard.as_mut().filter(|kept| kept.scan_id == scan_id) else {
            return Err(unknown_scan());
        };
        let scan = Arc::clone(&kept.scan);
        if let Some(stored) = kept.analysis.as_ref().filter(|it| it.was_made_with(&keep)) {
            return Ok((scan, Arc::clone(stored)));
        }
        let computation = Arc::new(Computation::new(keep, kept.cancel.clone()));
        let outdated = kept.analysis.replace(Arc::clone(&computation));
        drop(guard);
        drop(outdated);
        Ok((scan, computation))
    }

    /// Lets the next call compute anew after this computation failed.
    fn forget(&self, failed: &Arc<Computation>) {
        if let Some(kept) = self.lock().as_mut() {
            kept.analysis.take_if(|stored| Arc::ptr_eq(stored, failed));
        }
    }

    /// Makes this the running search of the result, and stops the one that was running.
    pub(super) fn begin_search(
        &self,
        scan_id: u64,
        search: Arc<Search>,
    ) -> Result<(), CommandError> {
        let mut guard = self.lock();
        let Some(kept) = guard.as_mut().filter(|kept| kept.scan_id == scan_id) else {
            return Err(unknown_scan());
        };
        if let Some(running) = kept.search.replace(search) {
            running.stop();
        }
        Ok(())
    }

    /// Stops the running search of this result, if there is one.
    pub(super) fn cancel_search(&self, scan_id: u64) {
        if let Some(kept) = self.lock().as_ref().filter(|kept| kept.scan_id == scan_id)
            && let Some(search) = &kept.search
        {
            search.stop();
        }
    }

    /// Takes a search out again and stores what it found, if it found something. Returns `false`, and
    /// stores nothing, if it was stopped: by the user, by a newer search or with its result.
    pub(super) fn end_search(
        &self,
        scan_id: u64,
        search: &Arc<Search>,
        found: Option<Found>,
    ) -> bool {
        let mut guard = self.lock();
        let Some(kept) = guard.as_mut().filter(|kept| kept.scan_id == scan_id) else {
            return false;
        };
        if kept
            .search
            .take_if(|running| Arc::ptr_eq(running, search))
            .is_none()
        {
            return false;
        }
        // Looked at under the lock, so that a search never finishes after it was cancelled.
        if search.is_stopped() {
            return false;
        }
        let outdated = found.and_then(|found| kept.found.replace(Arc::new(found)));
        drop(guard);
        drop(outdated);
        true
    }

    /// The result and what was found in it. `None` if no search has finished yet.
    pub(super) fn found(&self, scan_id: u64) -> Result<Option<Searched>, CommandError> {
        match &*self.lock() {
            Some(kept) if kept.scan_id == scan_id => Ok(kept
                .found
                .as_ref()
                .map(|found| (Arc::clone(&kept.scan), Arc::clone(found)))),
            _ => Err(unknown_scan()),
        }
    }

    /// The path of a directory in the scan, as it is on the disk.
    pub(crate) fn path(&self, scan_id: u64, directory: NodeId) -> Result<PathBuf, CommandError> {
        let scan = self.scan(scan_id)?;
        let node = scan.tree.get(directory);
        node.filter(|node| {
            node.kind() == Kind::Directory && !(scan.tree.is_disk() && directory == NodeId::ROOT)
        })
        .map(NodeRef::path)
        .ok_or_else(unknown_directory)
    }

    /// The result, and the snapshot that it was saved as. This blocks until it is saved.
    pub(super) fn saved(&self, scan_id: u64) -> Result<(Arc<Scan>, Saved), CommandError> {
        let (scan, saved) = match &*self.lock() {
            Some(kept) if kept.scan_id == scan_id => {
                (Arc::clone(&kept.scan), Arc::clone(&kept.saved))
            }
            _ => return Err(unknown_scan()),
        };
        match saved.wait() {
            Err(error) if error.code == ErrorCode::UnknownScan => Err(error.clone()),
            saved => Ok((scan, saved.clone())),
        }
    }

    /// What a snapshot says about the result. `read` runs once, also for callers that ask while it
    /// runs, and again after it failed or another snapshot was asked for.
    pub(super) fn since(
        &self,
        scan_id: u64,
        snapshot: SnapshotId,
        read: impl FnOnce(&Scan) -> Result<Since, CommandError>,
    ) -> Result<Arc<Since>, CommandError> {
        let mut guard = self.lock();
        let Some(kept) = guard.as_mut().filter(|kept| kept.scan_id == scan_id) else {
            return Err(unknown_scan());
        };
        let scan = Arc::clone(&kept.scan);
        let known = kept.since.as_ref().filter(|(known, _)| *known == snapshot);
        let (cell, outdated) = if let Some((_, cell)) = known {
            (Arc::clone(cell), None)
        } else {
            let cell = Arc::default();
            let outdated = kept.since.replace((snapshot, Arc::clone(&cell)));
            (cell, outdated)
        };
        drop(guard);
        drop(outdated);

        let outcome = cell.get_or_init(|| read(&scan).map(Arc::new)).clone();
        if outcome.is_err()
            && let Some(kept) = self.lock().as_mut()
        {
            kept.since.take_if(|(_, stored)| Arc::ptr_eq(stored, &cell));
        }
        outcome
    }

    pub(super) fn scan(&self, scan_id: u64) -> Result<Arc<Scan>, CommandError> {
        match &*self.lock() {
            Some(kept) if kept.scan_id == scan_id => Ok(Arc::clone(&kept.scan)),
            _ => Err(unknown_scan()),
        }
    }

    /// The sorted contents of a directory, from the cache if they are there.
    fn listing(
        &self,
        scan_id: u64,
        directory: NodeId,
        sort: Sort,
        since: Option<&Arc<Since>>,
    ) -> Result<(Arc<Scan>, Arc<Listing>), CommandError> {
        let scan = self.scan(scan_id)?;
        let since = since.filter(|_| sort.key == SortKey::Change);
        let key = (directory, sort, since.map(|since| since.snapshot().id));
        let cached = self.lock().as_ref().and_then(|kept| {
            if kept.scan_id != scan_id {
                return None;
            }
            let found = kept.listings.iter().find(|(kept_key, _)| *kept_key == key);
            found.map(|(_, listing)| Arc::clone(listing))
        });
        let listing = if let Some(listing) = cached {
            listing
        } else {
            // Two requests can both get here. Each sorts, and the second replaces the first.
            let since = since.map(Arc::as_ref);
            let listing = Listing::new(&scan, directory, sort, since);
            Arc::new(listing.ok_or_else(unknown_directory)?)
        };
        self.remember(scan_id, key, Arc::clone(&listing));
        Ok((scan, listing))
    }

    /// Makes a listing the most recently used one. Does nothing if its scan was replaced meanwhile.
    fn remember(&self, scan_id: u64, key: ListingKey, listing: Arc<Listing>) {
        let mut guard = self.lock();
        let Some(kept) = guard.as_mut().filter(|kept| kept.scan_id == scan_id) else {
            return;
        };
        kept.listings.retain(|(kept_key, _)| *kept_key != key);
        let excess = (kept.listings.len() + 1).saturating_sub(KEPT_LISTINGS);
        let evicted: Vec<_> = kept.listings.drain(..excess).collect();
        kept.listings.push((key, listing));
        drop(guard);
        drop(evicted);
    }
}

pub(super) fn unknown_scan() -> CommandError {
    CommandError::new(
        ErrorCode::UnknownScan,
        "the result of this scan is no longer kept, scan the folder again",
    )
}

fn unknown_directory() -> CommandError {
    CommandError::new(
        ErrorCode::UnknownDirectory,
        "this folder is not in the scan, go back to the scanned folder",
    )
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io::Write;
    use std::path::Path;
    use std::sync::mpsc;

    use reclaimfs_core::explore::{SortKey, TileContent};

    use super::super::tests::{Fixture, Held, TIMEOUT, scan_all};
    use super::super::{ScanEvent, Scans};
    use super::*;

    const BY_NAME: Sort = Sort {
        key: SortKey::Name,
        descending: false,
    };

    fn write(path: &Path, bytes: usize) {
        File::create_new(path)
            .unwrap()
            .write_all(&vec![1; bytes])
            .unwrap();
    }

    fn finished_id(events: &[ScanEvent]) -> u64 {
        match events.last() {
            Some(ScanEvent::Finished { scan_id, .. }) => *scan_id,
            other => panic!("expected a report, got {other:?}"),
        }
    }

    /// Scans the fixture and returns the root id and the scan id.
    fn scanned(scans: &Scans, fixture: &Fixture) -> (usize, u64) {
        let root = scans.add_root(fixture.0.clone()).id;
        (root, finished_id(&scan_all(scans, root)))
    }

    fn names(page: &DirectoryPage) -> Vec<&str> {
        page.items
            .iter()
            .map(|item| item.info.name.to_str().unwrap())
            .collect()
    }

    fn assert_unknown_scan(scans: &Scans, scan_id: u64) {
        let results = scans.results();
        let errors = [
            results
                .children(scan_id, NodeId::ROOT, BY_NAME, None, 0, 10)
                .unwrap_err(),
            results
                .position(scan_id, NodeId::ROOT, BY_NAME, None, NodeId::ROOT)
                .unwrap_err(),
            results.treemap(scan_id, NodeId::ROOT, None).unwrap_err(),
            results.large_files(scan_id, 0, 10).unwrap_err(),
        ];
        for error in errors {
            assert_eq!(error.code, ErrorCode::UnknownScan, "{error:?}");
        }
    }

    fn assert_kept(scans: &Scans, scan_id: u64) {
        let page = scans
            .results()
            .children(scan_id, NodeId::ROOT, BY_NAME, None, 0, 10);
        assert_eq!(page.unwrap().total, 2);
    }

    #[test]
    fn a_finished_scan_answers_for_pages_a_map_and_large_files() {
        let fixture = Fixture::new("queries");
        write(&fixture.0.join("web-app/bundle"), 100_000);
        let scans = Scans::default();
        let (_, id) = scanned(&scans, &fixture);
        let results = scans.results();

        let page = results
            .children(id, NodeId::ROOT, BY_NAME, None, 1, 10)
            .unwrap();
        assert_eq!((page.total, page.offset), (2, 1));
        assert_eq!(names(&page), ["web-app"]);
        let web_app = page.items[0].id;
        let position = |child| results.position(id, NodeId::ROOT, BY_NAME, None, child);
        assert_eq!(position(web_app), Ok(Some(1)));
        assert_eq!(position(NodeId::ROOT), Ok(None));
        let inside = results.children(id, web_app, BY_NAME, None, 0, 10).unwrap();
        assert_eq!(names(&inside), ["bundle"]);

        let tiles = results.treemap(id, web_app, None).unwrap();
        assert_eq!(tiles.len(), 2, "{tiles:?}");
        assert!(
            matches!(&tiles[1].content, TileContent::Item { name, .. } if name == "bundle"),
            "{tiles:?}"
        );

        let large = results.large_files(id, 100_000, 10).unwrap();
        assert_eq!(large.count, 1);
        assert_eq!(large.files[0].path, fixture.0.join("web-app/bundle"));
    }

    #[test]
    fn nothing_is_known_before_a_scan_or_about_another_id() {
        let scans = Scans::default();
        assert_unknown_scan(&scans, 1);

        let fixture = Fixture::new("other-id");
        let (_, id) = scanned(&scans, &fixture);
        assert_unknown_scan(&scans, id + 1);
    }

    #[test]
    fn a_file_or_a_missing_id_is_no_directory() {
        let fixture = Fixture::new("no-directory");
        let scans = Scans::default();
        let (_, id) = scanned(&scans, &fixture);
        let results = scans.results();
        let page = results
            .children(id, NodeId::ROOT, BY_NAME, None, 0, 1)
            .unwrap();
        assert_eq!(names(&page), ["notes"]);
        // There is no way to make an id but to receive one, as the UI sends it.
        let missing: NodeId = serde_json::from_str("999").unwrap();

        for directory in [page.items[0].id, missing] {
            let errors = [
                results
                    .children(id, directory, BY_NAME, None, 0, 10)
                    .unwrap_err(),
                results
                    .position(id, directory, BY_NAME, None, directory)
                    .unwrap_err(),
                results.treemap(id, directory, None).unwrap_err(),
            ];
            for error in errors {
                assert_eq!(error.code, ErrorCode::UnknownDirectory, "{error:?}");
            }
        }
    }

    #[test]
    fn a_cancelled_and_a_failed_scan_leave_the_result_and_a_finished_one_replaces_it() {
        let fixture = Fixture::new("replaced");
        let gone = Fixture::new("replaced-gone");
        let scans = Scans::default();
        let (root, first) = scanned(&scans, &fixture);
        let missing = scans.add_root(gone.0.clone()).id;
        drop(gone);

        let running = Held::start(&scans, root, false);
        assert_kept(&scans, first);
        scans.cancel(running.id);
        assert_eq!(running.finish(), [ScanEvent::Cancelled]);
        assert_kept(&scans, first);

        let events = scan_all(&scans, missing);
        assert!(matches!(events.last(), Some(ScanEvent::Failed { .. })));
        assert_kept(&scans, first);

        let second = finished_id(&scan_all(&scans, root));
        assert_unknown_scan(&scans, first);
        assert_kept(&scans, second);
    }

    #[test]
    fn a_scan_can_be_asked_about_as_soon_as_it_is_announced() {
        let fixture = Fixture::new("at-once");
        let scans = Scans::default();
        let root = scans.add_root(fixture.0.clone()).id;
        let (sender, answers) = mpsc::channel();
        let asking = scans.clone();

        scans
            .start(root, move |event| {
                if let ScanEvent::Finished { scan_id, .. } = event {
                    let page =
                        asking
                            .results()
                            .children(scan_id, NodeId::ROOT, BY_NAME, None, 0, 10);
                    sender.send(page.map(|page| page.total)).unwrap();
                }
                true
            })
            .unwrap();

        assert_eq!(answers.recv_timeout(TIMEOUT).unwrap(), Ok(2));
    }

    #[test]
    fn a_listing_is_sorted_once_while_it_is_among_the_last_used() {
        let fixture = Fixture::new("cache");
        let scans = Scans::default();
        let (_, id) = scanned(&scans, &fixture);
        let results = scans.results();
        let listing = |key, descending| {
            let sort = Sort { key, descending };
            results.listing(id, NodeId::ROOT, sort, None).unwrap().1
        };

        let first = listing(SortKey::Name, false);
        let second = listing(SortKey::Name, true);
        assert!(!Arc::ptr_eq(&first, &second));
        listing(SortKey::Size, false);
        listing(SortKey::Size, true);
        assert!(Arc::ptr_eq(&first, &listing(SortKey::Name, false)));

        // A fifth one pushes out the one that was used longest ago, which is `second`.
        listing(SortKey::Files, false);
        assert!(Arc::ptr_eq(&first, &listing(SortKey::Name, false)));
        assert!(!Arc::ptr_eq(&second, &listing(SortKey::Name, true)));
    }

    #[test]
    fn a_listing_does_not_outlive_its_scan() {
        let fixture = Fixture::new("outlive");
        let scans = Scans::default();
        let (root, first) = scanned(&scans, &fixture);
        let results = scans.results();
        let (_, listing) = results.listing(first, NodeId::ROOT, BY_NAME, None).unwrap();
        let watched = Arc::downgrade(&listing);
        drop(listing);
        assert!(watched.upgrade().is_some());

        fs::File::create_new(fixture.0.join("added")).unwrap();
        let second = finished_id(&scan_all(&scans, root));

        assert!(watched.upgrade().is_none());
        let page = results
            .children(second, NodeId::ROOT, BY_NAME, None, 0, 10)
            .unwrap();
        assert_eq!(names(&page), ["added", "notes", "web-app"]);
    }

    #[test]
    fn a_listing_that_was_sorted_for_a_replaced_scan_is_not_kept() {
        let fixture = Fixture::new("late");
        let scans = Scans::default();
        let (root, first) = scanned(&scans, &fixture);
        let results = scans.results();
        let key = (NodeId::ROOT, BY_NAME, None);
        let (_, late) = results.listing(first, NodeId::ROOT, BY_NAME, None).unwrap();

        let second = finished_id(&scan_all(&scans, root));
        results.remember(first, key, Arc::clone(&late));

        let (_, fresh) = results
            .listing(second, NodeId::ROOT, BY_NAME, None)
            .unwrap();
        assert!(!Arc::ptr_eq(&late, &fresh));
    }

    #[test]
    fn a_page_and_a_list_of_large_files_have_an_upper_bound() {
        let fixture = Fixture::new("bounds");
        for index in 0..=MAX_PAGE_ENTRIES {
            File::create_new(fixture.0.join(format!("web-app/{index}"))).unwrap();
        }
        let scans = Scans::default();
        let (_, id) = scanned(&scans, &fixture);
        let results = scans.results();
        let top = results
            .children(id, NodeId::ROOT, BY_NAME, None, 1, 1)
            .unwrap();
        assert_eq!(names(&top), ["web-app"]);

        let page = results
            .children(id, top.items[0].id, BY_NAME, None, 0, usize::MAX)
            .unwrap();
        assert_eq!((page.total, page.items.len()), (1001, 1000));

        // `notes` is one file more.
        let large = results.large_files(id, 0, usize::MAX).unwrap();
        assert_eq!((large.count, large.files.len()), (1002, 1000));
    }
}
