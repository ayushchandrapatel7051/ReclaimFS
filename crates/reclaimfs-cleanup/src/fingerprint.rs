//! Hashes over everything in an item, to notice any change after the preview.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::AsFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use reclaimfs_core::plan::Contents;
use reclaimfs_core::scan::CancelToken;
use rustix::fs::{Dir, FileType, OFlags};

use crate::handles::{Identity, open_in, open_in_tree};

/// A BLAKE3 hash.
pub(crate) type Digest = [u8; 32];

/// Stands for an item with everything in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Fingerprint {
    /// With the times of the last change, for the short time between a preview and the move.
    pub(crate) exact: Digest,
    /// Without them, for the journal. An item can lie in the trash for weeks, and the time of a file in
    /// it changes when one of its other names is removed, wherever that is.
    pub(crate) lasting: Digest,
}

/// Hashes what an item is and everything in it: name, kind, permissions, owner, inode, length and times.
/// No content is read.
///
/// Permissions and owners count, although a change of them also changes the time of the last change:
/// even [`Fingerprint::exact`] leaves that time out for files with several names, because removing one
/// of them changes it for all, and for the item itself, because moving it sets that time.
///
/// Directories are taken one after the other, each with its names sorted, so only the names of those
/// still to do are kept, and at most two are open at a time.
///
/// Fails if anything in it cannot be read, or if something else is mounted in it.
pub(crate) fn fingerprint(
    parent: impl AsFd,
    name: &OsStr,
    identity: &Identity,
    cancel: &CancelToken,
) -> io::Result<Fingerprint> {
    look_through(parent, name, identity, cancel).map(|(fingerprint, _)| fingerprint)
}

/// The same, and how much is in it.
pub(crate) fn look_through(
    parent: impl AsFd,
    name: &OsStr,
    identity: &Identity,
    cancel: &CancelToken,
) -> io::Result<(Fingerprint, Contents)> {
    let mut contents = Contents::default();
    let mut linked = HashSet::new();
    count(&mut contents, &mut linked, identity);
    let mut hashes = Hashes::default();
    // Records are collected and hashed a directory at a time. Many small pieces are far slower.
    let mut records = b"reclaimfs item 1".to_vec();
    let mut times = Vec::new();
    add(&mut records, b"", identity);
    hashes.update(&records, &times);
    if !identity.is_directory() {
        return Ok((hashes.finish(), contents));
    }
    let changed = || io::Error::other("it changed while it was being looked at");
    let top = open_in(parent, name, OFlags::DIRECTORY)?;
    // Opened by name, so make sure that it is the one that was looked at.
    if !Identity::of_open(&top)?.is_same_object(identity) {
        return Err(changed());
    }
    // Paths below the item, each with the inode that was seen there.
    let mut waiting = vec![(PathBuf::new(), identity.inode)];
    while let Some((inside, inode)) = waiting.pop() {
        let directory = open_in_tree(&top, &inside)?;
        if Identity::of_open(&directory)?.inode != inode {
            return Err(changed());
        }
        let mut names = names_in(&directory)?;
        names.sort_unstable();
        records.clear();
        times.clear();
        add_name(&mut records, inside.as_os_str().as_bytes());
        records.extend((names.len() as u64).to_le_bytes());
        for entry in names {
            if cancel.is_cancelled() {
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            let found = Identity::of(&directory, &entry)?;
            if found.mount != identity.mount || found.device != identity.device {
                return Err(io::Error::other("another volume is mounted in it"));
            }
            count(&mut contents, &mut linked, &found);
            add(&mut records, entry.as_bytes(), &found);
            let has_several_names = !found.is_directory() && found.names > 1;
            let changed = if has_several_names {
                0
            } else {
                found.changed_ns
            };
            times.extend(changed.to_le_bytes());
            if found.is_directory() {
                waiting.push((inside.join(entry), found.inode));
            }
        }
        hashes.update(&records, &times);
    }
    Ok((hashes.finish(), contents))
}

/// Counts as the scan does for a plan, so that the two can be compared. `linked` holds the inodes of the
/// files with several names that were counted.
fn count(contents: &mut Contents, linked: &mut HashSet<u64>, found: &Identity) {
    contents.entries += 1;
    if found.kind == FileType::RegularFile && (found.names == 1 || linked.insert(found.inode)) {
        contents.length_bytes = contents.length_bytes.saturating_add(found.length);
    }
}

/// One hash over the entries, and one over the times of their last change in the same order.
#[derive(Default)]
struct Hashes {
    entries: blake3::Hasher,
    times: blake3::Hasher,
}

impl Hashes {
    fn update(&mut self, entries: &[u8], times: &[u8]) {
        self.entries.update(entries);
        self.times.update(times);
    }

    fn finish(self) -> Fingerprint {
        let lasting = self.entries.finalize();
        let mut exact = blake3::Hasher::new();
        exact.update(lasting.as_bytes());
        exact.update(self.times.finalize().as_bytes());
        Fingerprint {
            exact: *exact.finalize().as_bytes(),
            lasting: *lasting.as_bytes(),
        }
    }
}

fn add_name(records: &mut Vec<u8>, name: &[u8]) {
    records.extend((name.len() as u64).to_le_bytes());
    records.extend_from_slice(name);
}

fn add(records: &mut Vec<u8>, name: &[u8], found: &Identity) {
    add_name(records, name);
    records.extend(found.kind.as_raw_mode().to_le_bytes());
    records.extend(found.mode.to_le_bytes());
    records.extend(found.owner.to_le_bytes());
    records.extend(found.group.to_le_bytes());
    records.extend(found.inode.to_le_bytes());
    records.extend(found.length.to_le_bytes());
    records.extend(found.modified_ns.to_le_bytes());
}

/// The names in an open directory, without `.` and `..`.
pub(crate) fn names_in(directory: impl AsFd) -> io::Result<Vec<OsString>> {
    let mut names = Vec::new();
    for entry in Dir::read_from(directory)? {
        let name = entry?.file_name().to_bytes().to_vec();
        if name != b"." && name != b".." {
            names.push(OsString::from_vec(name));
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests;
