//! Compares a copy that is to be removed with the one that stays, byte for byte.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::num::NonZeroU64;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileExt;
use std::path::{Component, Path, PathBuf};

use reclaimfs_core::scan::CancelToken;
use rustix::fs::{Advice, FileType, OFlags};

use crate::Checked;
use crate::checks::Held;
use crate::handles::{Identity, Mounts, open_in, open_parent};

/// How much of each file is read at once. It can be cancelled after each block.
const BLOCK: usize = 1024 * 1024;

/// Whether `stays` is another file with the same content as the held item at `source`, in a place where
/// it really stays. `items` are the paths of everything that the run removes.
pub(crate) fn with_stays(
    mounts: &Mounts,
    held: &Held,
    source: &Path,
    stays: &Path,
    items: &[PathBuf],
    cancel: &CancelToken,
) -> Checked<()> {
    if is_in_trash(stays) {
        return Err("The copy that should stay is in a trash folder.".to_owned());
    }
    if items.iter().any(|item| stays.starts_with(item)) {
        return Err("The copy that should stay is to be removed as well.".to_owned());
    }
    if held.identity.kind != FileType::RegularFile {
        return Err("It is not a file, so it cannot be a copy.".to_owned());
    }
    let (parent, name) = open_parent(mounts, stays)
        .map_err(|reason| format!("The copy that should stay cannot be reached. {reason}"))?;
    let other = Identity::of(&parent, name).map_err(unreadable)?;
    if other.kind != FileType::RegularFile {
        return Err("The copy that should stay is no longer a file.".to_owned());
    }
    if (other.device, other.inode) == (held.identity.device, held.identity.inode) {
        return Err(
            "The copy that should stay is the same file under another name, so there is only one \
             copy."
                .to_owned(),
        );
    }
    if other.length != held.identity.length {
        return Err(differs());
    }
    let (_, own_name) = crate::split(source)?;
    let item = open_file(&held.parent, own_name, &held.identity)?;
    let kept = open_file(&parent, name, &other)?;
    compare_content(&item, &kept, other.length, cancel)?;
    // A change while the two were read would not show in what was read before it.
    look_again(&item, &held.identity)?;
    look_again(&kept, &other)?;
    let (parent, name) = open_parent(mounts, stays)
        .map_err(|reason| format!("The copy that should stay cannot be reached. {reason}"))?;
    let now = Identity::of(&parent, name).map_err(unreadable)?;
    if now.is_unchanged(&other) {
        Ok(())
    } else {
        Err(changed())
    }
}

/// What is in a trash can be emptied at any time, so it does not count as staying.
fn is_in_trash(path: &Path) -> bool {
    let is_trash = |name: &OsStr| {
        let name = name.as_bytes();
        name == b"Trash"
            || name == b".Trash"
            || name
                .strip_prefix(b".Trash-")
                .is_some_and(|user| !user.is_empty() && user.iter().all(u8::is_ascii_digit))
    };
    path.parent().is_some_and(|around| {
        around
            .components()
            .any(|part| matches!(part, Component::Normal(name) if is_trash(name)))
    })
}

/// Opens a file and makes sure that it is the one that was looked at.
fn open_file(parent: &OwnedFd, name: &OsStr, expected: &Identity) -> Checked<File> {
    let file = File::from(open_in(parent, name, OFlags::empty()).map_err(unreadable)?);
    look_again(&file, expected)?;
    Ok(file)
}

fn look_again(file: &File, expected: &Identity) -> Checked<()> {
    if Identity::of_open(file)
        .map_err(unreadable)?
        .is_unchanged(expected)
    {
        Ok(())
    } else {
        Err(changed())
    }
}

/// Reads both in blocks, and lets go of each block so that large files do not push everything else out
/// of memory.
fn compare_content(item: &File, kept: &File, length: u64, cancel: &CancelToken) -> Checked<()> {
    let advise = |start, count, advice| {
        // Only advice. Nothing depends on it.
        for file in [item, kept] {
            let _ = rustix::fs::fadvise(file, start, NonZeroU64::new(count), advice);
        }
    };
    advise(0, length, Advice::Sequential);
    let (mut first, mut second) = (vec![0; BLOCK], vec![0; BLOCK]);
    let mut position = 0;
    while position < length {
        if cancel.is_cancelled() {
            return Err("It was cancelled.".to_owned());
        }
        let count = usize::try_from(length - position).map_or(BLOCK, |rest| rest.min(BLOCK));
        for (file, buffer) in [(item, &mut first), (kept, &mut second)] {
            file.read_exact_at(&mut buffer[..count], position)
                .map_err(unreadable)?;
        }
        if first[..count] != second[..count] {
            return Err(differs());
        }
        advise(position, count as u64, Advice::DontNeed);
        position += count as u64;
    }
    Ok(())
}

#[expect(clippy::needless_pass_by_value, reason = "for map_err")]
fn unreadable(error: io::Error) -> String {
    if error.kind() == io::ErrorKind::NotFound {
        return "The copy that should stay is gone.".to_owned();
    }
    format!("It could not be compared with the copy that stays: {error}.")
}

fn differs() -> String {
    "It is not the same as the copy that stays.".to_owned()
}

fn changed() -> String {
    "It or the copy that stays changed while the two were compared.".to_owned()
}

#[cfg(test)]
mod tests;
