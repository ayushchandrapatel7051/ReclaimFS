//! Finds out after a crash what became of the items that were under way.
//!
//! The journal says `started` before anything happens, so for such a row the disk is asked: where is
//! the recorded inode, on the recorded volume? The table is in `docs/SAFETY.md` "The journal". A place
//! that cannot be looked at proves nothing, so then the row stays open for a later start.
//!
//! Nothing is moved. The only thing that changes outside of the journal is that an info file of ours
//! without an item is removed from the trash.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::OwnedFd;
use std::path::Path;

use reclaimfs_core::scan::CancelToken;
use reclaimfs_core::store::Store;
use reclaimfs_core::store::journal::{Action, Item, ItemState, NewItem};
use reclaimfs_core::volumes;
use rustix::fs::OFlags;

use crate::fingerprint::fingerprint;
use crate::handles::{Identity, Mounts, open_directory, open_in};
use crate::purge::{Known, is_something_else};
use crate::{Cleaner, CleanupError, act, run, trash};

/// Info files that are longer are not of our making.
const INFO_LIMIT: u64 = 64 * 1024;

/// What is at one of the two places of an item.
enum Look {
    /// The item, by its inode, on its volume. With the folder around it.
    There(OwnedFd, Identity),
    /// Certainly not the item. With the nearest folder that is there.
    NotThere(OwnedFd),
    /// It cannot be told.
    Unknown,
}

/// How an open row ends, and why.
type End = (ItemState, Option<&'static str>);

/// Resolves every open row of the journal that can be resolved, and returns how many. The caller holds
/// the lock, so none of them is really under way.
pub(crate) fn recover(cleaner: &Cleaner) -> Result<usize, CleanupError> {
    let mut journal = cleaner.journal()?;
    let mounts = Mounts::read()?;
    let mut count = 0;
    for item in journal.journal()? {
        // What is on the disks here says nothing about them, so their rows stay as they are.
        if item.is_from_elsewhere {
            continue;
        }
        let end = match item.state {
            // The journal says `started` before anything happens, so this one was never touched.
            ItemState::Approved => Some((
                ItemState::Skipped,
                Some("ReclaimFS was stopped before it got to this, so it was not touched."),
            )),
            ItemState::Started => resolve(&mounts, &journal, &item).map(|end| {
                // Before the row is closed: after another crash it is then done again.
                tidy(cleaner, &mounts, &journal, &item, end)
            }),
            _ => None,
        };
        if let Some((state, detail)) = end {
            journal.set_item_state(item.id, state, None, detail, run::now())?;
            count += 1;
            if let Some(origin) = item.entry.origin
                && state == ItemState::Done
            {
                let _ = journal.forget_contents(origin);
            }
        }
    }
    Ok(count)
}

/// Says what became of an item that was under way, or `None` if that cannot be told now.
fn resolve(mounts: &Mounts, journal: &Store, item: &Item) -> Option<End> {
    let in_trash = item.trash_path.as_deref()?;
    let (from, to) = match item.action {
        Action::Trash => (item.entry.path.as_path(), in_trash),
        Action::Restore => (in_trash, item.entry.path.as_path()),
        Action::Purge => return resolve_purge(mounts, journal, item, in_trash),
    };
    let from = look(mounts, from, &item.entry);
    let destination = look(mounts, to, &item.entry);
    match (&destination, &from) {
        // The same file at both places has two names, and the move has not taken the first one away.
        (Look::There(target, _), Look::There(source, _)) => {
            sync(&[source, target])?;
            Some((ItemState::Failed, Some(not_moved(item.action))))
        }
        (Look::There(directory, found), other) => {
            // The move has to be on the disk before the journal may say that it is done.
            sync(&[directory])?;
            if let Look::NotThere(source) = other {
                sync(&[source])?;
            }
            let whole = is_whole(directory, to, found, &item.entry);
            let detail = match (item.action, whole) {
                (Action::Restore, false) => Some(
                    "It was put back, but something in it is not as it was when it went to the trash.",
                ),
                (_, false) => Some(
                    "It is in the trash, but not exactly as it was. Look at it in the trash of your \
                     desktop before you remove it.",
                ),
                (_, true) => None,
            };
            Some((ItemState::Done, detail))
        }
        (other, Look::There(directory, _)) => {
            sync(&[directory])?;
            if let Look::NotThere(target) = other {
                sync(&[target])?;
            }
            Some((ItemState::Failed, Some(not_moved(item.action))))
        }
        (Look::NotThere(first), Look::NotThere(second)) => {
            sync(&[first, second])?;
            Some((
                ItemState::Lost,
                Some(
                    "It is neither at its place nor in the trash. Somebody may have moved or removed \
                     it after ReclaimFS was stopped.",
                ),
            ))
        }
        _ => None,
    }
}

/// The same for a removal, which has no destination.
fn resolve_purge(mounts: &Mounts, journal: &Store, item: &Item, in_trash: &Path) -> Option<End> {
    match look_for_rest(mounts, journal, in_trash, item) {
        (Look::There(directory, _), is_whole) => {
            sync(&[&directory])?;
            Some(if is_whole {
                (
                    ItemState::Skipped,
                    Some("ReclaimFS was stopped before it removed this. It is still in the trash."),
                )
            } else {
                (
                    ItemState::Failed,
                    Some(
                        "ReclaimFS was stopped while it removed this. Only a part of it may be left \
                         in the trash.",
                    ),
                )
            })
        }
        // Somebody can have put back what was left of it, without `ReclaimFS`.
        (Look::NotThere(files), _) => {
            match look_for_rest(mounts, journal, &item.entry.path, item).0 {
                Look::There(directory, _) => {
                    sync(&[&files, &directory])?;
                    Some((
                        ItemState::Failed,
                        Some(
                            "ReclaimFS was stopped while it removed this. What was left of it is at \
                             its old place again.",
                        ),
                    ))
                }
                Look::NotThere(_) => {
                    sync(&[&files])?;
                    Some((ItemState::Done, None))
                }
                Look::Unknown => None,
            }
        }
        (Look::Unknown, _) => None,
    }
}

/// Looks for what a removal has left at one place, and says whether that is the whole item. The number
/// of a folder is free once it is removed, and a new one of the same name soon gets it, for example when
/// packages are installed again. So there is also a look at what is in it.
fn look_for_rest(mounts: &Mounts, journal: &Store, path: &Path, item: &Item) -> (Look, bool) {
    let found = look(mounts, path, &item.entry);
    let Look::There(directory, identity) = &found else {
        return (found, false);
    };
    if is_whole(directory, path, identity, &item.entry) {
        return (found, true);
    }
    // Without the note about the contents nothing says that it is something else.
    let noted = item.entry.origin.and_then(|origin| {
        let entries = journal.contents(origin).ok().flatten()?;
        Known::read(&entries)
    });
    match (found, noted) {
        (Look::There(directory, _), Some(known)) if is_something_else(mounts, path, &known) => {
            (Look::NotThere(directory), false)
        }
        (found, _) => (found, false),
    }
}

fn not_moved(action: Action) -> &'static str {
    if action == Action::Trash {
        "ReclaimFS was stopped before it moved this. It is still at its place."
    } else {
        "ReclaimFS was stopped before it put this back. It is still in the trash."
    }
}

/// Looks for an item at one place, through handles and without following a symlink.
fn look(mounts: &Mounts, path: &Path, entry: &NewItem) -> Look {
    let Ok((parent, name)) = crate::split(path) else {
        return Look::Unknown;
    };
    // A volume that is not mounted leaves its mount point, which is on another volume.
    let is_on_volume =
        |path: &Path| volumes::lasting_key(path).as_deref() == Some(entry.volume_key.as_str());
    let mut above = parent;
    let directory = loop {
        match open_directory(mounts, above) {
            Ok(directory) => break directory,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let Some(next) = above.parent() else {
                    return Look::Unknown;
                };
                above = next;
            }
            // A symlink or a file on the way, another volume, or no permission.
            Err(_) => return Look::Unknown,
        }
    };
    if above == parent {
        match Identity::of(&directory, name) {
            // Something mounted on it hides what is below.
            Ok(found)
                if mounts.any_in(path)
                    || Identity::of_open(&directory)
                        .map_or(true, |around| around.mount != found.mount) =>
            {
                return Look::Unknown;
            }
            Ok(found) if found.inode == entry.inode && is_on_volume(path) => {
                return Look::There(directory, found);
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Look::Unknown,
        }
    }
    if is_on_volume(above) {
        Look::NotThere(directory)
    } else {
        Look::Unknown
    }
}

/// `None` if the disk does not confirm what is there.
fn sync(directories: &[&OwnedFd]) -> Option<()> {
    directories.iter().try_for_each(act::sync).ok()
}

/// Whether everything in it is still as it was.
fn is_whole(directory: &OwnedFd, path: &Path, found: &Identity, entry: &NewItem) -> bool {
    path.file_name().is_some_and(|name| {
        fingerprint(directory, name, found, &CancelToken::default())
            .is_ok_and(|now| now.lasting == entry.fingerprint)
    })
}

/// Brings the info file in line with where the item is. One without its item is removed, if it is ours.
/// An item in the trash without one cannot come from a crash, because the file is on the disk before the
/// item is moved, so somebody else removed it. That is only noted: `ReclaimFS` can still put it back.
fn tidy(cleaner: &Cleaner, mounts: &Mounts, journal: &Store, item: &Item, end: End) -> End {
    let Some(in_trash) = item.trash_path.as_deref() else {
        return end;
    };
    let Some((files, name)) = in_trash.parent().zip(in_trash.file_name()) else {
        return end;
    };
    let Some(trash_directory) = files.parent() else {
        return end;
    };
    let (Ok(files), Ok(info)) = (
        open_directory(mounts, files),
        open_directory(mounts, &trash_directory.join("info")),
    ) else {
        return end;
    };
    let info_name = trash::info_name(name);
    let is_missing = |directory: &OwnedFd, name: &OsStr| {
        Identity::of(directory, name).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    };
    if !is_missing(&files, name) {
        let is_unlisted = item.action == Action::Trash && is_missing(&info, &info_name);
        return match end {
            (ItemState::Done, None) if is_unlisted => (
                ItemState::Done,
                Some(
                    "It is in the trash, but the trash of your desktop does not list it. You can put \
                     it back from ReclaimFS.",
                ),
            ),
            _ => end,
        };
    }
    // Where it was before it went to the trash, which is what the info file says.
    let original = match item.entry.origin {
        None => Some(item.entry.path.clone()),
        Some(origin) => journal
            .journal_item(origin)
            .ok()
            .flatten()
            .map(|origin| origin.entry.path),
    };
    let is_ours = original.is_some_and(|original| {
        is_info_of(cleaner, mounts, &info, &info_name, &original, in_trash)
    });
    if is_ours && act::remove_file(&info, &info_name).is_ok() {
        let _ = act::sync(&info);
    }
    end
}

/// Whether an info file is the one that was written for the item from `original` under this name.
fn is_info_of(
    cleaner: &Cleaner,
    mounts: &Mounts,
    info: &OwnedFd,
    info_name: &OsStr,
    original: &Path,
    in_trash: &Path,
) -> bool {
    let Some(name) = in_trash.file_name() else {
        return false;
    };
    let Ok(place) = trash::choose(mounts, &cleaner.data_home, original) else {
        return false;
    };
    let Ok(expected) = place.info_text(original, jiff::Timestamp::UNIX_EPOCH) else {
        return false;
    };
    // Everything up to the date, which is the only part that depends on when it was written.
    let Some(length) = expected
        .windows(b"DeletionDate=".len())
        .rposition(|part| part == b"DeletionDate=")
    else {
        return false;
    };
    let read = || -> io::Result<Vec<u8>> {
        let file = open_in(info, info_name, OFlags::empty())?;
        let found = Identity::of_open(&file)?;
        if found.owner != rustix::process::geteuid().as_raw() || found.length > INFO_LIMIT {
            return Err(io::Error::other("not of our making"));
        }
        let mut text = Vec::new();
        File::from(file).take(INFO_LIMIT).read_to_end(&mut text)?;
        Ok(text)
    };
    place.path_of(name) == in_trash
        && read().is_ok_and(|text| text.starts_with(&expected[..length]))
}

#[cfg(test)]
mod tests;
