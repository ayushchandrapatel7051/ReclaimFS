//! Looks at files and reads them, as little of them as possible.

use std::collections::HashMap;
use std::fs::{self, File, Metadata};
use std::io;
use std::os::unix::fs::{FileExt, MetadataExt};

use crate::open::open;
use crate::scan::CancelToken;
use crate::store::{Digest, FileState};
use crate::tree::{NodeId, NodeRef};

/// How much of the beginning and of the end is compared before a file is read completely.
const END: u64 = 16 * 1024;

/// How much is read at once. The search can be cancelled after each block.
pub(super) const BLOCK: usize = 1024 * 1024;

/// Whether the digest of the ends of a file this long is the digest of everything in it.
pub(super) fn ends_are_everything(length: u64) -> bool {
    length <= 2 * END
}

/// Why a file was not compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Skipped {
    /// It cannot be opened or read.
    Unreadable,
    /// It is not what the scan saw, or it changed while it was read.
    Changed,
    /// The search was cancelled.
    Cancelled,
}

impl From<io::Error> for Skipped {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound
            | io::ErrorKind::NotADirectory
            | io::ErrorKind::UnexpectedEof => Self::Changed,
            _ => Self::Unreadable,
        }
    }
}

/// Which folders of the scan are still folders, so that each is looked at only once.
pub(super) type Folders = HashMap<NodeId, bool>;

/// The state of a file of the scan, without opening it. `device` is the filesystem that the scan was
/// made on.
pub(super) fn state_of(
    node: NodeRef<'_>,
    device: u64,
    folders: &mut Folders,
) -> Result<FileState, Skipped> {
    // A symlink in place of a folder would lead to another file, perhaps to one that is compared
    // under its own name as well.
    for folder in node.ancestors().take_while(|dir| !dir.is_disk_heading()) {
        match folders.get(&folder.id()) {
            // Then the folders around it were looked at, too.
            Some(true) => break,
            Some(false) => return Err(Skipped::Changed),
            None => {}
        }
        let is_folder = fs::symlink_metadata(folder.path())?.is_dir();
        if !is_folder {
            folders.insert(folder.id(), false);
            return Err(Skipped::Changed);
        }
    }
    // Only now, since all of them are folders.
    for folder in node.ancestors().take_while(|dir| !dir.is_disk_heading()) {
        if folders.insert(folder.id(), true).is_some() {
            break;
        }
    }

    let metadata = fs::symlink_metadata(node.path())?;
    let names = node.linked_file().map_or(1, |file| file.names);
    if !metadata.is_file()
        || metadata.dev() != device
        || metadata.len() != node.apparent_bytes()
        || metadata.mtime() != node.modified()
        // A new name would keep the space in use.
        || metadata.nlink() > names
    {
        return Err(Skipped::Changed);
    }
    Ok(state(&metadata))
}

/// A file that is open for reading.
#[derive(Debug)]
pub(super) struct Content {
    pub(super) file: File,
    state: FileState,
}

impl Content {
    /// Opens a file that is still in this state.
    pub(super) fn open(
        node: NodeRef<'_>,
        device: u64,
        expected: FileState,
    ) -> Result<Self, Skipped> {
        let path = node.path();
        let file = match open(&path) {
            Ok(file) => file,
            Err(error) => {
                // Something else can be there now, such as a symlink, which is not followed.
                let now = fs::symlink_metadata(&path)?;
                return Err(if state(&now) == expected {
                    error.into()
                } else {
                    Skipped::Changed
                });
            }
        };
        let content = Self {
            file,
            state: expected,
        };
        if content.file.metadata()?.dev() != device {
            return Err(Skipped::Changed);
        }
        content.has_not_changed()?;
        Ok(content)
    }

    /// The digest of the first and last blocks. Reads at most twice [`END`]. `on_read` hears how many
    /// bytes each read returned.
    pub(super) fn ends(
        &self,
        buffer: &mut Vec<u8>,
        cancel: &CancelToken,
        mut on_read: impl FnMut(u64),
    ) -> Result<Digest, Skipped> {
        let mut hasher = blake3::Hasher::new();
        let length = self.state.length;
        let first = length.min(END);
        let last = (length - first).min(END);
        for (start, count) in [(0, first), (length - last, last)] {
            self.hash(&mut hasher, start, count, buffer, cancel, &mut on_read)?;
        }
        self.has_not_changed()?;
        Ok(*hasher.finalize().as_bytes())
    }

    /// The digest of everything.
    pub(super) fn whole(
        &self,
        buffer: &mut Vec<u8>,
        cancel: &CancelToken,
        mut on_read: impl FnMut(u64),
    ) -> Result<Digest, Skipped> {
        let mut hasher = blake3::Hasher::new();
        let length = self.state.length;
        self.hash(&mut hasher, 0, length, buffer, cancel, &mut on_read)?;
        self.has_not_changed()?;
        Ok(*hasher.finalize().as_bytes())
    }

    fn hash(
        &self,
        hasher: &mut blake3::Hasher,
        start: u64,
        count: u64,
        buffer: &mut Vec<u8>,
        cancel: &CancelToken,
        on_read: &mut impl FnMut(u64),
    ) -> Result<(), Skipped> {
        let end = start + count;
        let mut position = start;
        while position < end {
            if cancel.is_cancelled() {
                return Err(Skipped::Cancelled);
            }
            let wanted = usize::try_from(end - position).map_or(BLOCK, |rest| rest.min(BLOCK));
            if buffer.len() < wanted {
                buffer.resize(wanted, 0);
            }
            let read = match self.file.read_at(&mut buffer[..wanted], position) {
                Ok(0) => return Err(Skipped::Changed),
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            };
            hasher.update(&buffer[..read]);
            position += read as u64;
            on_read(read as u64);
        }
        Ok(())
    }

    /// What was read counts only if the file is still in the same state.
    pub(super) fn has_not_changed(&self) -> Result<(), Skipped> {
        if state(&self.file.metadata()?) == self.state {
            Ok(())
        } else {
            Err(Skipped::Changed)
        }
    }
}

fn state(metadata: &Metadata) -> FileState {
    // Wraps around after 584 years, so no two times of a real file look the same.
    let nanoseconds =
        |seconds: i64, rest: i64| seconds.wrapping_mul(1_000_000_000).wrapping_add(rest);
    FileState {
        inode: metadata.ino(),
        length: metadata.len(),
        modified_ns: nanoseconds(metadata.mtime(), metadata.mtime_nsec()),
        changed_ns: nanoseconds(metadata.ctime(), metadata.ctime_nsec()),
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::MetadataExt;

    use super::super::tests::Sample;
    use super::*;

    #[test]
    fn a_cancelled_search_stops_after_the_block_that_it_is_reading() {
        let sample = Sample::new(&[("a", &vec![1; 3 * BLOCK])]);
        let scan = sample.scan();
        let node = scan.tree.find(&sample.path().join("a")).unwrap();
        let device = fs::metadata(sample.path()).unwrap().dev();
        let expected = state_of(node, device, &mut Folders::new()).unwrap();
        let content = Content::open(node, device, expected).unwrap();

        let cancel = CancelToken::default();
        let mut read = 0;
        let result = content.whole(&mut Vec::new(), &cancel, |count| {
            read += count;
            cancel.cancel();
        });
        assert_eq!(result, Err(Skipped::Cancelled));
        assert_eq!(read, BLOCK as u64);
    }

    #[test]
    fn the_ends_of_a_short_file_are_everything_in_it() {
        for length in [1, END, END + 1, 2 * END] {
            let bytes: Vec<u8> = (0..length).map(|at| at.to_le_bytes()[1]).collect();
            let sample = Sample::new(&[("a", &bytes)]);
            let scan = sample.scan();
            let node = scan.tree.find(&sample.path().join("a")).unwrap();
            let device = fs::metadata(sample.path()).unwrap().dev();
            let expected = state_of(node, device, &mut Folders::new()).unwrap();
            let content = Content::open(node, device, expected).unwrap();
            let ends = content.ends(&mut Vec::new(), &CancelToken::default(), |_| {});
            assert!(ends_are_everything(length));
            assert_eq!(ends, Ok(*blake3::hash(&bytes).as_bytes()), "{length}");
        }
    }
}
