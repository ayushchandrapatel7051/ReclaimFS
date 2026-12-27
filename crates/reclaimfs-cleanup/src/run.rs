//! Carries out an approved preview, one item after the other.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use reclaimfs_core::detect::Reclaimable;
use reclaimfs_core::plan::{PlanItem, Recheck, RecheckError, Subject};
use reclaimfs_core::scan::CancelToken;
use reclaimfs_core::store::journal::{Action, ItemId, ItemState, RunId};
use reclaimfs_core::store::{Store, StoreError};
use serde::Serialize;

use crate::checks::{Held, hold};
use crate::fingerprint::fingerprint;
use crate::handles::{Identity, Mounts};
use crate::preview::{Approved, Prepared, Preview, Way, lossy, total_of_rest};
use crate::trash::{self, Place, Trash};
use crate::{
    Checked, Cleaner, CleanupError, act, compare, lock, purge, recover, restore, unix_seconds, verb,
};

/// How far a run is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunProgress {
    /// Items that are finished.
    pub done: usize,
    /// All items.
    pub total: usize,
    /// The item that is next, for display only. Empty at the end.
    #[serde(serialize_with = "crate::preview::lossy")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub current: PathBuf,
}

/// What a run has done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunReport {
    /// What was approved.
    pub action: Action,
    /// Every item, in the order in which they were handled.
    pub items: Vec<ItemResult>,
    /// Why it stopped before the end, as a sentence. `None` if it did not.
    pub stopped: Option<String>,
    /// What the filesystem should have got back by now.
    pub expected: Reclaimable,
    /// By how much the free space has grown. Other programs change it too. `None` if nobody can tell.
    pub measured_bytes: Option<u64>,
}

/// What became of one item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ItemResult {
    /// Its row in the journal.
    pub item: ItemId,
    /// Where it was, for display only.
    #[serde(serialize_with = "lossy")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub path: PathBuf,
    /// What it is.
    pub what: String,
    /// Disk space in use.
    pub allocated_bytes: u64,
    /// How far it got.
    pub state: ItemState,
    /// Why it was skipped or failed, as a sentence.
    pub detail: Option<String>,
}

/// The points between two changes, at which a test can end the process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// The journal says that the item is under way.
    Journaled,
    /// The trash knows where the item was.
    InfoWritten,
    /// The item is at its new place, or a purge has removed the first entry.
    Moved,
    /// The item is where it belongs, and that is on the disk.
    Synced,
    /// The trash no longer lists an item that was put back or removed.
    InfoRemoved,
    /// The journal says how it ended.
    Closed,
}

/// What a run needs for each item.
pub(crate) struct Tools<'a> {
    pub(crate) mounts: Mounts,
    pub(crate) journal: Store,
    pub(crate) cancel: &'a CancelToken,
    /// What speaks against an item at this moment, besides the item itself.
    pub(crate) objections: &'a dyn Fn(&PlanItem) -> Vec<String>,
    /// Where all items of the run are. [`carry_out`] fills it in.
    pub(crate) items: Vec<PathBuf>,
    /// Does nothing outside of tests.
    pub(crate) at: &'a dyn Fn(Step),
}

/// How an item ended if it was not carried out.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    /// Nothing was touched.
    Skipped(String),
    /// Something was tried.
    Failed(String),
    /// Something is not as it can be. Nothing else may be touched in this run.
    Stop(String),
    /// It was moved or removed, but that may not be on the disk. Nothing else may be touched in this
    /// run, and the row stays open: the next start looks where the item is.
    Unsure(String),
}

impl From<String> for Miss {
    fn from(reason: String) -> Self {
        Self::Skipped(reason)
    }
}

pub(crate) fn run(
    cleaner: &Cleaner,
    approved: Approved,
    cancel: &CancelToken,
    on_progress: impl FnMut(RunProgress),
) -> Result<RunReport, CleanupError> {
    let _lock = lock::take(&cleaner.database)?;
    recover::recover(cleaner)?;
    let recheck = match &approved.0.plan {
        None => None,
        Some(plan) => {
            let (scan, analysis) = cleaner.options()?;
            Some(
                Recheck::new(plan, &scan, &analysis, cancel).map_err(|error| match error {
                    RecheckError::Cancelled => CleanupError::Cancelled,
                    error => CleanupError::Recheck(error),
                })?,
            )
        }
    };
    let objections = |item: &PlanItem| match &recheck {
        Some(recheck) => recheck.objections(item),
        None => vec!["Nothing is known about what is around it.".to_owned()],
    };
    let tools = Tools {
        mounts: Mounts::read()?,
        journal: cleaner.journal()?,
        cancel,
        objections: &objections,
        items: Vec::new(),
        at: &|_| {},
    };
    carry_out(approved, tools, on_progress)
}

/// The same with everything given. The caller holds the lock.
pub(crate) fn carry_out(
    Approved(preview, digest): Approved,
    mut tools: Tools<'_>,
    mut on_progress: impl FnMut(RunProgress),
) -> Result<RunReport, CleanupError> {
    let entries: Vec<_> = preview
        .items
        .iter()
        .map(|item| item.entry.clone())
        .collect();
    let shown = preview.describe();
    tools.items = preview
        .items
        .iter()
        .map(|item| item.source.clone())
        .collect();
    let expected = shown.freed_now;
    let (run, ids) = tools.journal.begin_run(
        preview.action,
        digest,
        expected.certain_bytes(),
        &entries,
        now(),
    )?;
    let measure = purge::FreeSpace::before(&preview.items);

    let total = preview.items.len();
    let mut results: Vec<ItemResult> = Vec::with_capacity(total);
    let mut stopped = None;
    for (item, &id) in preview.items.iter().zip(&ids) {
        if stopped.is_none() && tools.cancel.is_cancelled() {
            stopped = Some("It was cancelled.".to_owned());
        }
        on_progress(RunProgress {
            done: results.len(),
            total,
            current: item.shown.path.clone(),
        });
        let outcome = if stopped.is_some() {
            Err(Miss::Skipped("The cleanup stopped before it.".to_owned()))
        } else {
            match &item.way {
                Way::Trash { item: plan, place } => to_trash(&mut tools, id, item, plan, place),
                Way::Purge => purge::carry_out(&mut tools, id, item),
                Way::Restore { .. } => restore::carry_out(&mut tools, id, item),
            }
        };
        let (state, detail) = match outcome {
            Ok(()) => (ItemState::Done, None),
            Err(Miss::Skipped(reason)) => (ItemState::Skipped, Some(reason)),
            Err(Miss::Failed(reason)) => (ItemState::Failed, Some(reason)),
            Err(Miss::Stop(reason)) => {
                stopped = Some(reason.clone());
                (ItemState::Failed, Some(reason))
            }
            Err(Miss::Unsure(reason)) => {
                stopped = Some(reason.clone());
                (ItemState::Started, Some(reason))
            }
        };
        let state = fits_the_journal(&tools.journal, id, state);
        let written = if state == ItemState::Started {
            // It says so already.
            Ok(())
        } else {
            tools
                .journal
                .set_item_state(id, state, None, detail.as_deref(), now())
        };
        (tools.at)(Step::Closed);
        results.push(ItemResult {
            item: id,
            path: item.shown.path.clone(),
            what: item.shown.what.clone(),
            allocated_bytes: item.shown.allocated_bytes,
            state,
            detail,
        });
        // Without the journal nothing else may be touched. The next start finds out what is missing.
        if let Err(error) = written {
            stopped = Some(journal_failed(&error));
        }
    }
    on_progress(RunProgress {
        done: total,
        total,
        current: PathBuf::new(),
    });
    let measured_bytes = measure.after();
    close(&mut tools.journal, run, measured_bytes, &mut stopped);
    Ok(RunReport {
        action: preview.action,
        expected: expected_of(&preview, expected, &results),
        items: results,
        stopped,
        measured_bytes,
    })
}

/// What should have come back by now. What was skipped gives nothing back.
fn expected_of(preview: &Preview, of_all: Reclaimable, results: &[ItemResult]) -> Reclaimable {
    let is_done = |result: &ItemResult| result.state == ItemState::Done;
    if preview.action != Action::Purge || results.iter().all(is_done) {
        return of_all;
    }
    let items = preview.items.iter().zip(results);
    let done: Vec<_> = items
        .filter(|(_, result)| is_done(result))
        .map(|(item, _)| item)
        .collect();
    // Of these, nobody knows how much has gone.
    let is_partly =
        |result: &ItemResult| matches!(result.state, ItemState::Failed | ItemState::Started);
    let of_part = results
        .iter()
        .any(is_partly)
        .then_some(Reclaimable::Unknown);
    Reclaimable::total(std::iter::once(total_of_rest(&done)).chain(of_part))
}

/// Without `started` in the journal nothing was touched, so the item counts as skipped.
pub(crate) fn fits_the_journal(journal: &Store, id: ItemId, state: ItemState) -> ItemState {
    match (journal.journal_item(id), state) {
        (Ok(Some(row)), ItemState::Failed) if row.state == ItemState::Approved => {
            ItemState::Skipped
        }
        _ => state,
    }
}

fn close(journal: &mut Store, run: RunId, measured: Option<u64>, stopped: &mut Option<String>) {
    if let Err(error) = journal.finish_run(run, measured, now()) {
        stopped.get_or_insert_with(|| journal_failed(&error));
    }
}

pub(crate) fn journal_failed(error: &StoreError) -> String {
    format!("The journal could not be written: {error}.")
}

/// Repeats all checks and moves one item to the trash.
fn to_trash(
    tools: &mut Tools<'_>,
    id: ItemId,
    item: &Prepared,
    plan: &PlanItem,
    place: &Place,
) -> Result<(), Miss> {
    let objections = (tools.objections)(plan);
    if !objections.is_empty() {
        return Err(Miss::Skipped(objections.join(" ")));
    }
    let held = check(tools, item)?;
    if let Subject::Copy { stays } = &plan.subject {
        compare_with_stays(tools, &held, item, stays)?;
    }
    let trash = trash::open(&tools.mounts, place)?;
    let (_, name) = crate::split(&item.source)?;
    let info = place.info_text(&item.entry.path, jiff::Timestamp::now())?;

    // A name that is free now can be taken a moment later, so both steps say if it is.
    for new_name in trash::names(name) {
        let goes_to = place.path_of(&new_name);
        journal_start(tools, id, &goes_to)?;
        let info_name = trash::info_name(&new_name);
        match act::create_file(&trash.info, &info_name, &info) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(failed(Action::Trash, &error)),
        }
        let moved = act::sync(&trash.info).and_then(|()| {
            (tools.at)(Step::InfoWritten);
            act::rename(&held.parent, name, &trash.files, &new_name)
        });
        if let Err(error) = moved {
            // Nothing has moved, so the trash must not list it.
            let _ = act::remove_file(&trash.info, &info_name);
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                continue;
            }
            return Err(match trash::why_not_moved(&error) {
                Some(reason) => Miss::Skipped(reason.to_owned()),
                None => failed(Action::Trash, &error),
            });
        }
        (tools.at)(Step::Moved);
        return after_move(tools, &trash, &held, item, name, &new_name, &goes_to);
    }
    Err(Miss::Skipped(
        "There is no free name in the trash.".to_owned(),
    ))
}

/// Between the last check and the move somebody could have swapped the item. If what arrived is not what
/// was approved, it goes back, and the run ends.
fn after_move(
    tools: &Tools<'_>,
    trash: &Trash,
    held: &Held,
    item: &Prepared,
    name: &OsStr,
    new_name: &OsStr,
    goes_to: &Path,
) -> Result<(), Miss> {
    let at = goes_to.display();
    if let Err(reason) = is_same(&trash.files, new_name, item, tools.cancel) {
        let back = act::rename(&trash.files, new_name, &held.parent, name);
        return Err(Miss::Stop(match back {
            Ok(()) => {
                // Only once the way back is on the disk. A power failure could otherwise leave it in
                // the trash without the file that lists it.
                if act::sync(&trash.files)
                    .and_then(|()| act::sync(&held.parent))
                    .is_ok()
                {
                    let _ = act::remove_file(&trash.info, &trash::info_name(new_name));
                    let _ = act::sync(&trash.info);
                }
                format!(
                    "Something else was at its place at the last moment, so it was put back: {reason}"
                )
            }
            Err(error) => format!(
                "Something else was at its place at the last moment. It could not be put back ({error}), \
                 so it is in the trash, at {at}."
            ),
        }));
    }
    act::sync(&trash.files)
        .and_then(|()| act::sync(&held.parent))
        .map_err(|error| {
            Miss::Unsure(format!(
                "It was moved to the trash, at {at}, but the disk did not confirm that: {error}."
            ))
        })?;
    (tools.at)(Step::Synced);
    Ok(())
}

/// The same after an item was put back. If it is the wrong one, it returns to the trash, which still
/// lists it.
pub(crate) fn after_restore(
    tools: &Tools<'_>,
    held: &Held,
    parent: &std::os::fd::OwnedFd,
    item: &Prepared,
    name: &OsStr,
) -> Result<(), Miss> {
    if let Err(reason) = is_same(parent, name, item, tools.cancel) {
        let (_, trashed) = crate::split(&item.source)?;
        let back = act::rename(parent, name, &held.parent, trashed);
        return Err(Miss::Stop(match back {
            Ok(()) => {
                let _ = act::sync(&held.parent);
                let _ = act::sync(parent);
                format!(
                    "Something else was in the trash at the last moment, so it was left there: {reason}"
                )
            }
            Err(error) => format!(
                "Something else was in the trash at the last moment. It is at {} now, because it could \
                 not be returned: {error}.",
                item.entry.path.display()
            ),
        }));
    }
    act::sync(parent)
        .and_then(|()| act::sync(&held.parent))
        .map_err(|error| {
            Miss::Unsure(format!(
                "It was put back, but the disk did not confirm that: {error}."
            ))
        })?;
    (tools.at)(Step::Synced);
    Ok(())
}

/// Looks at an item again and compares it with the preview.
pub(crate) fn check(tools: &Tools<'_>, item: &Prepared) -> Checked<Held> {
    let held = hold(&tools.mounts, &item.source, tools.cancel)?;
    match item.way {
        Way::Trash { .. } => held.compare(&item.identity, &item.fingerprint)?,
        Way::Purge | Way::Restore { .. } => {
            tools
                .mounts
                .check_volume(&held.parent, &item.entry.volume_key)?;
            held.compare_in_trash(&item.identity, &item.fingerprint)?;
        }
    }
    Ok(held)
}

/// Whether what is at a name is the item, apart from what moving it changes.
pub(crate) fn is_same(
    directory: impl std::os::fd::AsFd,
    name: &OsStr,
    item: &Prepared,
    cancel: &CancelToken,
) -> Checked<()> {
    let found = Identity::of(&directory, name).map_err(|error| format!("{error}."))?;
    if !found.is_same_object(&item.identity) {
        return Err("it is not the same.".to_owned());
    }
    // Once an item is moved, a cancelled check would leave open whether it is the right one.
    let _ = cancel;
    let now = fingerprint(&directory, name, &found, &CancelToken::default())
        .map_err(|error| format!("{error}."))?;
    let is_same = match item.way {
        Way::Trash { .. } => now == item.fingerprint,
        Way::Purge | Way::Restore { .. } => now.lasting == item.fingerprint.lasting,
    };
    if is_same {
        Ok(())
    } else {
        Err("its contents are not the same.".to_owned())
    }
}

/// Notes that an item is under way, before anything happens to it (S9).
pub(crate) fn journal_start(
    tools: &mut Tools<'_>,
    id: ItemId,
    trash_path: &Path,
) -> Result<(), Miss> {
    tools
        .journal
        .set_item_state(id, ItemState::Started, Some(trash_path), None, now())
        .map_err(|error| Miss::Stop(journal_failed(&error)))?;
    (tools.at)(Step::Journaled);
    Ok(())
}

pub(crate) fn failed(action: Action, error: &std::io::Error) -> Miss {
    Miss::Failed(format!("Could not {}: {error}.", verb(action)))
}

/// Compares the copy with the one that stays, byte for byte.
fn compare_with_stays(
    tools: &Tools<'_>,
    held: &Held,
    item: &Prepared,
    stays: &Path,
) -> Checked<()> {
    compare::with_stays(
        &tools.mounts,
        held,
        &item.source,
        stays,
        &tools.items,
        tools.cancel,
    )
}

pub(crate) fn now() -> i64 {
    unix_seconds(SystemTime::now())
}
