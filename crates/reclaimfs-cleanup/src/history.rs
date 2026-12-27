//! What was cleaned up, and where it is now.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use reclaimfs_core::store::journal::{Action, Item, ItemId, ItemState};
use rustix::fs::FileType;
use serde::Serialize;

use crate::handles::{Identity, Mounts, open_directory, volume_key};
use crate::preview::lossy;
use crate::{Cleaner, CleanupError, purge};

/// Everything that was moved to the trash, the last first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CleanupHistory {
    /// The items.
    pub items: Vec<CleanedItem>,
    /// Disk space still in this computer's trash, counted once per file. Unknown if an item is
    /// unreachable or cannot be measured.
    pub in_trash_bytes: Option<u64>,
}

/// Something that the user agreed to move to the trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CleanedItem {
    /// Its row in the journal.
    pub item: ItemId,
    /// Where it was, for display only.
    #[serde(serialize_with = "lossy")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub path: PathBuf,
    /// What it is.
    pub what: String,
    /// Disk space it used.
    pub allocated_bytes: u64,
    /// When that was, in Unix seconds.
    pub at: i64,
    /// Where it is now.
    pub whereabouts: Whereabouts,
    /// Why something did not work, as a sentence.
    pub detail: Option<String>,
}

/// Where something is that was to be moved to the trash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Whereabouts {
    /// In the trash, as it was. It can be put back or removed for good.
    InTrash,
    /// It was moved to the trash, but is not there any more. Perhaps somebody emptied the trash.
    Gone,
    /// `ReclaimFS` put it back.
    Restored,
    /// `ReclaimFS` removed it for good.
    Purged,
    /// A removal was interrupted, so only a part of it is left in the trash.
    PartlyPurged,
    /// Its trash cannot be reached or its volume cannot be verified.
    Unreachable,
    /// It was cleaned up on another computer or by another user, so nothing can be told about it here.
    Elsewhere,
    /// It was never moved, because a check failed.
    NotMoved,
    /// After a crash it was found at neither place.
    Lost,
}

/// What later runs have left of an item that is in the trash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Left {
    /// Nothing was removed.
    Whole,
    /// A removal stopped before the end.
    Partly,
    /// A removal has started, and the journal does not say how it ended.
    UnderWay,
    /// It was put back.
    Restored,
    /// It was removed for good.
    Purged,
}

/// Reads this off the purges and restores of an item, in the order of the journal.
pub(crate) fn left<'a>(later: impl IntoIterator<Item = &'a Item>) -> Left {
    let mut left = Left::Whole;
    for row in later {
        match (row.action, row.state) {
            (Action::Restore, ItemState::Done) => return Left::Restored,
            (Action::Purge, ItemState::Done) => return Left::Purged,
            // Only a row that was started has the place in the trash. One that was skipped has not.
            (Action::Purge, ItemState::Started) if row.trash_path.is_some() => {
                left = Left::UnderWay;
            }
            (Action::Purge, ItemState::Failed | ItemState::Lost) if row.trash_path.is_some() => {
                left = Left::Partly;
            }
            _ => {}
        }
    }
    left
}

/// The directories of one trash, opened once for all its items.
struct OpenTrash {
    files: Option<OwnedFd>,
    info: Option<OwnedFd>,
    /// The persistent key of the opened filesystem, asked for once per trash.
    volume: Option<String>,
}

/// Looks at the places in the trash and checks the volume before trusting an inode.
struct Looker {
    mounts: Mounts,
    trashes: HashMap<PathBuf, OpenTrash>,
    // Entries in different items, even from different runs, can share an inode.
    total: Option<purge::Amount>,
}

impl Looker {
    fn look(&mut self, item: &Item) -> (Whereabouts, Option<String>) {
        let Some((files, name)) = item
            .trash_path
            .as_deref()
            .and_then(|path| crate::split(path).ok())
        else {
            return (Whereabouts::Gone, None);
        };
        let mounts = &self.mounts;
        let trash = self.trashes.entry(files.to_path_buf()).or_insert_with(|| {
            let info = files.parent().map(|trash| trash.join("info"));
            let open = open_directory(mounts, files);
            let volume = match &open {
                Ok(directory) => mounts.volume_of(directory),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => volume_at(files),
                Err(_) => None,
            };
            OpenTrash {
                files: open.ok(),
                info: info.and_then(|info| open_directory(mounts, &info).ok()),
                volume,
            }
        });
        if trash.volume.as_ref() != Some(&item.entry.volume_key) {
            return unreachable();
        }
        // Findings are folders, and duplicates are files.
        let kind = if item.entry.stays.is_some() {
            FileType::RegularFile
        } else {
            FileType::Directory
        };
        let Some(files) = &trash.files else {
            return (Whereabouts::Gone, None);
        };
        let found = match Identity::of(files, name) {
            Ok(identity) if identity.inode == item.entry.inode && identity.kind == kind => identity,
            Ok(_) => return (Whereabouts::Gone, None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return (Whereabouts::Gone, None);
            }
            Err(_) => return unreachable(),
        };
        if !Identity::of_open(files)
            .is_ok_and(|parent| parent.mount == found.mount && parent.device == found.device)
        {
            return unreachable();
        }
        if let Some(total) = &mut self.total {
            let Ok(amount) = purge::measure_at(files, name, &found) else {
                self.total = None;
                return (
                    Whereabouts::InTrash,
                    Some("Its contents could not be measured. Its size is unknown.".to_owned()),
                );
            };
            total.add_all(&amount);
        }
        let is_listed = trash
            .info
            .as_ref()
            .is_some_and(|info| Identity::of(info, &crate::trash::info_name(name)).is_ok());
        let detail =
            "The trash of your desktop does not list it. You can put it back from ReclaimFS.";
        (
            Whereabouts::InTrash,
            (!is_listed).then(|| detail.to_owned()),
        )
    }
}

fn elsewhere() -> (Whereabouts, Option<String>) {
    (Whereabouts::Elsewhere, Some(crate::ELSEWHERE.to_owned()))
}

fn unreachable() -> (Whereabouts, Option<String>) {
    let detail = "Its original volume could not be verified. Check that it is mounted.";
    (Whereabouts::Unreachable, Some(detail.to_owned()))
}

/// The key of the filesystem that is at this path now, or around it if the path is gone.
fn volume_at(path: &Path) -> Option<String> {
    let existing = path.ancestors().find(|around| around.exists())?;
    volume_key(existing).ok()
}

pub(crate) fn read(cleaner: &Cleaner) -> Result<CleanupHistory, CleanupError> {
    // What an interrupted run left open. While another cleanup runs, this does nothing.
    let _ = cleaner.recover();
    let journal = cleaner.journal()?;
    let items = journal.journal()?;
    let mut later: HashMap<ItemId, Vec<&Item>> = HashMap::new();
    for item in &items {
        if let Some(origin) = item.entry.origin {
            later.entry(origin).or_default().push(item);
        }
    }
    let mut looker = Looker {
        mounts: Mounts::read()?,
        trashes: HashMap::new(),
        total: Some(purge::Amount::default()),
    };
    let mut list = Vec::new();
    for item in items
        .iter()
        .rev()
        .filter(|item| item.action == Action::Trash)
    {
        let after = later.get(&item.id).map_or(&[][..], Vec::as_slice);
        let (whereabouts, found) = match item.state {
            ItemState::Done => match left(after.iter().copied()) {
                Left::Restored => (Whereabouts::Restored, None),
                Left::Purged => (Whereabouts::Purged, None),
                _ if item.is_from_elsewhere => elsewhere(),
                Left::Whole => looker.look(item),
                Left::Partly | Left::UnderWay => match looker.look(item) {
                    (Whereabouts::InTrash, detail) => (Whereabouts::PartlyPurged, detail),
                    other => other,
                },
            },
            ItemState::Started if item.is_from_elsewhere => elsewhere(),
            // Under way, unless it could not be looked for: then it may have been moved.
            ItemState::Started
                if item.trash_path.as_deref().is_some_and(|path| {
                    volume_at(path).as_ref() != Some(&item.entry.volume_key)
                }) =>
            {
                unreachable()
            }
            ItemState::Approved | ItemState::Started => continue,
            ItemState::Lost => (Whereabouts::Lost, None),
            ItemState::Skipped | ItemState::Failed => (Whereabouts::NotMoved, None),
        };
        if whereabouts == Whereabouts::Unreachable {
            looker.total = None;
        }
        // Why the last try did not work says more than what happened before it.
        let last_problem = after.last().and_then(|row| row.detail.clone());
        list.push(CleanedItem {
            item: item.id,
            path: item.entry.path.clone(),
            what: item.entry.what.clone(),
            allocated_bytes: item.entry.allocated_bytes,
            at: item.changed_at,
            whereabouts,
            detail: found.or(last_problem).or_else(|| item.detail.clone()),
        });
    }
    Ok(CleanupHistory {
        items: list,
        in_trash_bytes: looker.total.as_ref().map(purge::Amount::allocated_bytes),
    })
}
