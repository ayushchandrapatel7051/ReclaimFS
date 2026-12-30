//! The steps of a search.
//!
//! First every candidate is looked at without opening it, and what an earlier search read of it is
//! looked up. Then threads read what is still missing. Only the calling thread uses the store and
//! reports progress.
//!
//! A search can have millions of candidates, so what it keeps of them is in a few flat vectors, sorted
//! and walked in runs.

use std::cmp::Reverse;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::explore::by_path;
use crate::scan::{CancelToken, Scan, threads_for};
use crate::store::{Digest, Digests, FileState, Store, StoreError};
use crate::tree::{NodeId, NodeRef};

use super::candidates::Candidate;
use super::content::{self, Content, Folders, Skipped};
use super::extents::Blocks;
use super::pool::work_through;
use super::{Group, OneCopy, SearchError, SearchOptions, SearchProgress, SearchStep};

/// What is read is remembered when this many files are waiting, so that a crash loses little.
const BATCH: usize = 10_000;

/// And after this time, since large files take long.
const BATCH_AGE: Duration = Duration::from_secs(5);

/// What a search needs of the [`Store`]. Tests stand in for it.
pub(super) trait Memory {
    /// See [`Store::digests`].
    fn digests(
        &self,
        volume: &str,
        files: &[FileState],
        found: &mut dyn FnMut(usize, Digests),
    ) -> Result<(), StoreError>;

    /// See [`Store::remember`].
    fn remember(
        &mut self,
        volume: &str,
        files: &[(FileState, Digests)],
        now: i64,
    ) -> Result<(), StoreError>;
}

impl Memory for Store {
    fn digests(
        &self,
        volume: &str,
        files: &[FileState],
        found: &mut dyn FnMut(usize, Digests),
    ) -> Result<(), StoreError> {
        Store::digests(self, volume, files, found)
    }

    fn remember(
        &mut self,
        volume: &str,
        files: &[(FileState, Digests)],
        now: i64,
    ) -> Result<(), StoreError> {
        Store::remember(self, volume, files, now)
    }
}

/// What the steps found out.
#[derive(Debug, Default)]
pub(super) struct Found {
    /// In no particular order.
    pub(super) groups: Vec<Group>,
    pub(super) unreadable_count: u64,
    pub(super) changed_count: u64,
    pub(super) read_bytes: u64,
    pub(super) store_problem: Option<StoreError>,
}

impl Found {
    fn count(&mut self, skipped: Skipped) {
        match skipped {
            Skipped::Unreadable => self.unreadable_count += 1,
            Skipped::Changed => self.changed_count += 1,
            // The search ends with an error then.
            Skipped::Cancelled => {}
        }
    }
}

/// A candidate that is still what the scan saw.
#[derive(Debug, Clone, Copy)]
struct Item {
    file: NodeId,
    state: FileState,
}

/// What is known of the content of an [`Item`].
#[derive(Debug, Clone, Copy, Default)]
struct Known {
    ends: Option<Digest>,
    whole: Option<Digest>,
}

/// An item to read completely.
#[derive(Debug, Clone, Copy)]
struct Job {
    item: u32,
    /// Its position among the groups of files with the same length and ends.
    group: u32,
}

/// Uses the store, until it fails for the first time.
struct Keeper<'a, M> {
    /// The store and the key of the filesystem.
    store: Option<(&'a mut M, String)>,
    now: i64,
    waiting: Vec<(FileState, Digests)>,
    since: Instant,
    problem: Option<StoreError>,
}

impl<M: Memory> Keeper<'_, M> {
    /// Fills in what the store knows of the items.
    fn look_up(
        &mut self,
        items: &[Item],
        known: &mut [Known],
        cancel: &CancelToken,
    ) -> Result<(), SearchError> {
        let Some((store, volume)) = &self.store else {
            return Ok(());
        };
        let mut states = Vec::with_capacity(BATCH.min(items.len()));
        for (items, known) in items.chunks(BATCH).zip(known.chunks_mut(BATCH)) {
            if cancel.is_cancelled() {
                return Err(SearchError::Cancelled);
            }
            states.clear();
            states.extend(items.iter().map(|item| item.state));
            let result = store.digests(volume, &states, &mut |position, digests| {
                if let Some(known) = known.get_mut(position) {
                    known.ends = Some(digests.ends);
                    known.whole = digests.whole;
                }
            });
            if let Err(error) = result {
                self.problem = Some(error);
                self.store = None;
                break;
            }
        }
        Ok(())
    }

    fn add(&mut self, state: FileState, ends: Digest, whole: Option<Digest>) {
        if self.store.is_some() {
            self.waiting.push((state, Digests { ends, whole }));
            self.save_if_due();
        }
    }

    fn save_if_due(&mut self) {
        if self.waiting.len() >= BATCH || self.since.elapsed() >= BATCH_AGE {
            self.save();
        }
    }

    fn save(&mut self) {
        self.since = Instant::now();
        if let Some((store, volume)) = &mut self.store
            && !self.waiting.is_empty()
            && let Err(error) = store.remember(volume, &self.waiting, self.now)
        {
            self.problem = Some(error);
            self.store = None;
        }
        self.waiting.clear();
    }
}

/// Reports how far the search is.
struct Reporter<F> {
    on_progress: F,
    interval: Duration,
    last: Instant,
    /// The figures of the running step, without what is being read right now.
    progress: SearchProgress,
    sent: SearchProgress,
}

impl<F: FnMut(SearchProgress)> Reporter<F> {
    fn new(on_progress: F, interval: Duration) -> Self {
        let nothing = SearchProgress {
            step: SearchStep::Comparing,
            done_files: 0,
            total_files: 0,
            done_bytes: 0,
            total_bytes: 0,
        };
        Self {
            on_progress,
            interval,
            last: Instant::now(),
            progress: nothing,
            sent: nothing,
        }
    }

    fn send(&mut self, progress: SearchProgress) {
        self.sent = progress;
        self.last = Instant::now();
        (self.on_progress)(progress);
    }

    fn start(&mut self, progress: SearchProgress) {
        self.progress = progress;
        self.send(progress);
    }

    fn done(&mut self, length: u64) {
        self.progress.done_files += 1;
        self.progress.done_bytes = self.progress.done_bytes.saturating_add(length);
    }

    /// `partly` are the bytes that were read of files that are not done.
    fn tick(&mut self, partly: u64) {
        if self.last.elapsed() < self.interval {
            return;
        }
        let mut progress = self.progress;
        progress.done_bytes = progress.done_bytes.saturating_add(partly);
        if progress != self.sent {
            self.send(progress);
        }
    }

    fn end(&mut self) {
        if self.sent != self.progress {
            self.send(self.progress);
        }
    }
}

/// What all steps need.
struct Search<'a, M, F> {
    scan: &'a Scan,
    threads: usize,
    cancel: &'a CancelToken,
    keeper: Keeper<'a, M>,
    reporter: Reporter<F>,
    found: Found,
}

/// Compares the candidates with each other. `store` comes with the key of the filesystem in it, and
/// `interval` is the shortest time between two reports of progress within a step.
pub(super) fn run<M: Memory>(
    scan: &Scan,
    candidates: Vec<Candidate>,
    options: &SearchOptions,
    store: Option<(&mut M, String)>,
    cancel: &CancelToken,
    interval: Duration,
    on_progress: impl FnMut(SearchProgress),
) -> Result<Found, SearchError> {
    if cancel.is_cancelled() {
        return Err(SearchError::Cancelled);
    }
    let root = scan.tree.first_directory().path();
    let mut search = Search {
        scan,
        threads: options
            .threads
            .map_or_else(|| threads_for(&root), std::num::NonZeroUsize::get),
        cancel,
        keeper: Keeper {
            store,
            now: options.now,
            waiting: Vec::new(),
            since: Instant::now(),
            problem: None,
        },
        reporter: Reporter::new(on_progress, interval),
        found: Found::default(),
    };
    let result = search.steps(candidates);
    // Also after an error: what was read stays true.
    search.keeper.save();
    result?;
    search.found.store_problem = search.keeper.problem;
    Ok(search.found)
}

impl<M: Memory, F: FnMut(SearchProgress)> Search<'_, M, F> {
    fn steps(&mut self, candidates: Vec<Candidate>) -> Result<(), SearchError> {
        let (items, mut known) = self.compare(candidates)?;
        self.keeper.save();
        let members = self.read(&items, &mut known)?;
        let same = same_content(&items, &known, members);
        drop(known);
        self.finish(items, &same)
    }

    /// The first step. Returns the candidates that are as the scan saw them, in the order of their
    /// inodes, and the ends of all that share their length with another one.
    fn compare(
        &mut self,
        mut candidates: Vec<Candidate>,
    ) -> Result<(Vec<Item>, Vec<Known>), SearchError> {
        let total_bytes = candidates
            .iter()
            .fold(0, |sum: u64, file| sum.saturating_add(file.length));
        self.reporter.start(SearchProgress {
            step: SearchStep::Comparing,
            done_files: 0,
            total_files: candidates.len() as u64,
            done_bytes: 0,
            total_bytes,
        });

        // In the order of the scan, files of one folder follow each other.
        candidates.sort_unstable_by_key(|candidate| candidate.file);
        let items = self.look_at(&candidates)?;
        drop(candidates);
        let items = self.drop_alone(items);

        let mut known = vec![Known::default(); items.len()];
        self.keeper.look_up(&items, &mut known, self.cancel)?;
        let mut jobs = Vec::new();
        for (position, (item, known)) in (0..).zip(items.iter().zip(&mut known)) {
            if known.ends.is_none() {
                jobs.push(position);
                continue;
            }
            if content::ends_are_everything(item.state.length) {
                known.whole = known.ends;
            }
            self.reporter.done(item.state.length);
        }
        self.read_ends(&items, &mut known, &jobs)?;
        self.reporter.end();
        Ok((items, known))
    }

    /// Looks at every candidate without opening it.
    fn look_at(&mut self, candidates: &[Candidate]) -> Result<Vec<Item>, SearchError> {
        let scan = self.scan;
        let Self {
            reporter, found, ..
        } = self;
        let mut items = Vec::with_capacity(candidates.len());
        work_through(
            self.threads,
            candidates,
            self.cancel,
            reporter.interval.max(Duration::from_millis(1)),
            |candidate: &Candidate, folders: &mut Folders| {
                content::state_of(
                    scan.tree.node(candidate.file),
                    scan.tree.device(candidate.file),
                    folders,
                )
            },
            |result| {
                match result {
                    Some((candidate, Ok(state))) => items.push(Item {
                        file: candidate.file,
                        state,
                    }),
                    Some((candidate, Err(skipped))) => {
                        found.count(skipped);
                        reporter.done(candidate.length);
                    }
                    None => {}
                }
                reporter.tick(0);
            },
        )?;
        if self.cancel.is_cancelled() {
            return Err(SearchError::Cancelled);
        }
        Ok(items)
    }

    /// Drops the items that cannot have a copy any more, and sorts the rest by their inodes.
    fn drop_alone(&mut self, mut items: Vec<Item>) -> Vec<Item> {
        // Two candidates with one inode were two files when they were scanned. Since then something
        // was moved, and nobody can tell which of the two paths still means what it did.
        let identity = |item: &Item| (self.scan.tree.device(item.file), item.state.inode);
        items.sort_unstable_by_key(|item| (identity(item), item.file));
        let mut unique = Vec::with_capacity(items.len());
        for same in items.chunk_by(|a, b| identity(a) == identity(b)) {
            if let [item] = same {
                unique.push(*item);
            } else {
                for item in same {
                    self.found.count(Skipped::Changed);
                    self.reporter.done(item.state.length);
                }
            }
        }
        items.clear();

        unique.sort_unstable_by_key(|item| item.state.length);
        for same in unique.chunk_by(|a, b| a.state.length == b.state.length) {
            if same.len() > 1 {
                items.extend_from_slice(same);
            } else {
                self.reporter.done(same[0].state.length);
            }
        }
        items.sort_unstable_by_key(|item| item.state.inode);
        items
    }

    fn read_ends(
        &mut self,
        items: &[Item],
        known: &mut [Known],
        jobs: &[u32],
    ) -> Result<(), SearchError> {
        let (scan, cancel) = (self.scan, self.cancel);
        let Self {
            keeper,
            reporter,
            found,
            ..
        } = self;
        work_through(
            self.threads,
            jobs,
            cancel,
            reporter.interval.max(Duration::from_millis(1)),
            |&position: &u32, buffer: &mut Vec<u8>| {
                let item = items[position as usize];
                let mut read = 0;
                let ends = Content::open(
                    scan.tree.node(item.file),
                    scan.tree.device(item.file),
                    item.state,
                )
                .and_then(|content| content.ends(buffer, cancel, |count| read += count));
                (ends, read)
            },
            |result| {
                if let Some((&position, (ends, read))) = result {
                    let item = items[position as usize];
                    found.read_bytes += read;
                    match ends {
                        Ok(ends) => {
                            let whole =
                                content::ends_are_everything(item.state.length).then_some(ends);
                            known[position as usize] = Known {
                                ends: Some(ends),
                                whole,
                            };
                            keeper.add(item.state, ends, whole);
                        }
                        Err(skipped) => found.count(skipped),
                    }
                    reporter.done(item.state.length);
                }
                keeper.save_if_due();
                reporter.tick(0);
            },
        )?;
        if cancel.is_cancelled() {
            return Err(SearchError::Cancelled);
        }
        Ok(())
    }

    /// The second step: reads the files completely that share length and ends with another one.
    /// Returns all of those.
    fn read(&mut self, items: &[Item], known: &mut [Known]) -> Result<Vec<u32>, SearchError> {
        let key = |position: u32| {
            let position = position as usize;
            (items[position].state.length, known[position].ends)
        };
        let mut members: Vec<u32> = (0..)
            .zip(known.iter())
            .filter(|(_, known)| known.ends.is_some())
            .map(|(position, _)| position)
            .collect();
        members.sort_unstable_by_key(|&position| (key(position), position));

        let mut progress = SearchProgress {
            step: SearchStep::Reading,
            done_files: 0,
            total_files: 0,
            done_bytes: 0,
            total_bytes: 0,
        };
        let mut kept = Vec::with_capacity(members.len());
        let mut jobs = Vec::new();
        // How many files of each group can still be compared.
        let mut alive = Vec::new();
        for same in members.chunk_by(|&a, &b| key(a) == key(b)) {
            if same.len() < 2 {
                continue;
            }
            // There are fewer groups than items, and those have positions of 32 bits.
            let group = u32::try_from(alive.len()).unwrap_or(u32::MAX);
            alive.push(AtomicU32::new(
                u32::try_from(same.len()).unwrap_or(u32::MAX),
            ));
            for &item in same {
                let length = items[item as usize].state.length;
                progress.total_files += 1;
                progress.total_bytes = progress.total_bytes.saturating_add(length);
                if known[item as usize].whole.is_some() {
                    progress.done_files += 1;
                    progress.done_bytes = progress.done_bytes.saturating_add(length);
                } else {
                    jobs.push(Job { item, group });
                }
                kept.push(item);
            }
        }
        drop(members);
        // The longest first, so that no thread is left alone with a large file at the end.
        jobs.sort_unstable_by_key(|job| (Reverse(items[job.item as usize].state.length), job.item));
        self.reporter.start(progress);
        self.read_whole(items, known, &jobs, &alive)?;
        self.reporter.end();
        Ok(kept)
    }

    fn read_whole(
        &mut self,
        items: &[Item],
        known: &mut [Known],
        jobs: &[Job],
        alive: &[AtomicU32],
    ) -> Result<(), SearchError> {
        let (scan, cancel) = (self.scan, self.cancel);
        let Self {
            keeper,
            reporter,
            found,
            ..
        } = self;
        // Bytes read of the files whose results have not arrived.
        let partly = AtomicU64::new(0);
        work_through(
            self.threads,
            jobs,
            cancel,
            reporter.interval.max(Duration::from_millis(1)),
            |job: &Job, buffer: &mut Vec<u8>| {
                let item = items[job.item as usize];
                let alive = &alive[job.group as usize];
                let mut read = 0;
                if alive.load(Ordering::Relaxed) < 2 {
                    return (Ok(None), read);
                }
                let whole = Content::open(
                    scan.tree.node(item.file),
                    scan.tree.device(item.file),
                    item.state,
                )
                .and_then(|content| {
                    content.whole(buffer, cancel, |count| {
                        read += count;
                        partly.fetch_add(count, Ordering::Relaxed);
                    })
                });
                if whole.is_err() {
                    alive.fetch_sub(1, Ordering::Relaxed);
                }
                (whole.map(Some), read)
            },
            |result| {
                if let Some((job, (whole, read))) = result {
                    let item = items[job.item as usize];
                    partly.fetch_sub(read, Ordering::Relaxed);
                    found.read_bytes += read;
                    match whole {
                        Ok(Some(whole)) => {
                            let known = &mut known[job.item as usize];
                            known.whole = Some(whole);
                            if let Some(ends) = known.ends {
                                keeper.add(item.state, ends, Some(whole));
                            }
                        }
                        // The last one of its group: there is nothing to compare it with.
                        Ok(None) => {}
                        Err(skipped) => found.count(skipped),
                    }
                    reporter.done(item.state.length);
                }
                keeper.save_if_due();
                reporter.tick(partly.load(Ordering::Relaxed));
            },
        )?;
        if cancel.is_cancelled() {
            return Err(SearchError::Cancelled);
        }
        Ok(())
    }

    /// Finds out who uses the blocks of the copies, and builds the groups.
    fn finish(&mut self, items: Vec<Item>, same: &SameContent) -> Result<(), SearchError> {
        let tree = &self.scan.tree;
        let can_share = self.scan.can_share_blocks();
        let mut blocks = Vec::new();
        if can_share {
            blocks = self.look_at_blocks(&items, &same.members)?;
        }
        let files: Vec<NodeId> = same
            .members
            .iter()
            .map(|&item| items[item as usize].file)
            .collect();
        // With many groups the result needs a lot of memory itself.
        drop(items);

        let mut groups = Vec::with_capacity(same.ends.len());
        let mut start = 0;
        for &end in &same.ends {
            let mut copies = Vec::with_capacity(end - start);
            for position in start..end {
                let file = files[position];
                let blocks = if can_share {
                    blocks[position]
                } else {
                    Some(Blocks::unshared(tree.node(file).allocated_bytes()))
                };
                copies.extend(blocks.map(|blocks| OneCopy {
                    file,
                    other_names: Vec::new(),
                    blocks,
                }));
            }
            start = end;
            if copies.len() > 1 {
                let length = tree.node(copies[0].file).apparent_bytes();
                copies.sort_unstable_by(|a, b| by_path(tree.node(a.file), tree.node(b.file)));
                groups.push(Group { length, copies });
            }
        }
        enter_other_names(self.scan, &mut groups);
        self.found.groups = groups;
        Ok(())
    }

    /// The blocks of each member, or `None` if it changed meanwhile. This is never remembered: another
    /// file can start to share blocks without this one changing.
    fn look_at_blocks(
        &mut self,
        items: &[Item],
        members: &[u32],
    ) -> Result<Vec<Option<Blocks>>, SearchError> {
        let jobs: Vec<(u32, u32)> = (0..).zip(members.iter().copied()).collect();
        let mut blocks = vec![None; members.len()];
        let (scan, cancel) = (self.scan, self.cancel);
        let Self {
            reporter, found, ..
        } = self;
        work_through(
            self.threads,
            &jobs,
            cancel,
            reporter.interval.max(Duration::from_millis(1)),
            |&(_, item): &(u32, u32), (): &mut ()| {
                let item = items[item as usize];
                let node = scan.tree.node(item.file);
                Content::open(node, scan.tree.device(item.file), item.state).and_then(|content| {
                    let blocks = if scan.tree.sharing(item.file) == Some(false) {
                        Blocks::unshared(node.allocated_bytes())
                    } else {
                        Blocks::of(&content.file, node.allocated_bytes())
                    };
                    content.has_not_changed()?;
                    Ok(blocks)
                })
            },
            |result| match result {
                Some((&(position, _), Ok(of_file))) => {
                    blocks[position as usize] = Some(of_file);
                }
                Some((_, Err(skipped))) => found.count(skipped),
                None => {}
            },
        )?;
        if cancel.is_cancelled() {
            return Err(SearchError::Cancelled);
        }
        Ok(blocks)
    }
}

/// Groups of items with the same content. All members are in one vector, because one for each group
/// would need several times the memory.
struct SameContent {
    members: Vec<u32>,
    /// Where each group ends in `members`. The next one starts there.
    ends: Vec<usize>,
}

/// Sorts the members by their whole content, and keeps what occurs more than once.
fn same_content(items: &[Item], known: &[Known], mut members: Vec<u32>) -> SameContent {
    let key = |position: u32| {
        let position = position as usize;
        (items[position].state.length, known[position].whole)
    };
    members.retain(|&position| known[position as usize].whole.is_some());
    members.sort_unstable_by_key(|&position| (key(position), position));
    let mut ends = Vec::new();
    let mut kept = 0;
    let mut start = 0;
    while start < members.len() {
        let count = members[start..]
            .iter()
            .take_while(|&&member| key(member) == key(members[start]))
            .count();
        if count > 1 {
            members.copy_within(start..start + count, kept);
            kept += count;
            ends.push(kept);
        }
        start += count;
    }
    members.truncate(kept);
    SameContent { members, ends }
}

/// Finds the other names of the copies, with one pass over the scan for all of them.
fn enter_other_names(scan: &Scan, groups: &mut [Group]) {
    let number = |id: NodeId| scan.tree.node(id).linked_file().map(|file| file.number);
    let mut wanted: Vec<u32> = groups
        .iter()
        .flat_map(|group| &group.copies)
        .filter_map(|copy| number(copy.file))
        .collect();
    if wanted.is_empty() {
        return;
    }
    wanted.sort_unstable();
    let mut names: Vec<(u32, NodeId)> = scan
        .tree
        .nodes()
        .filter(|node| node.is_counted_elsewhere())
        .filter_map(|node| Some((number(node.id())?, node.id())))
        .filter(|(number, _)| wanted.binary_search(number).is_ok())
        .collect();
    names.sort_unstable();
    let node = |id: NodeId| -> NodeRef<'_> { scan.tree.node(id) };
    for copy in groups.iter_mut().flat_map(|group| &mut group.copies) {
        let Some(number) = number(copy.file) else {
            continue;
        };
        let start = names.partition_point(|&(other, _)| other < number);
        let end = names.partition_point(|&(other, _)| other <= number);
        copy.other_names = names[start..end].iter().map(|&(_, id)| id).collect();
        copy.other_names
            .sort_unstable_by(|&a, &b| by_path(node(a), node(b)));
    }
}
