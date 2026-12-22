//! The reference walker: the simplest way to measure a tree, short enough to check by reading. It is
//! the yardstick for the real scanner and shares nothing with it except [`Entry`].

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use reclaimfs_core::scan::Entry;
use reclaimfs_core::tree::Kind;

/// One entry and, for a directory, everything below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Measured {
    pub(crate) kind: Kind,
    pub(crate) allocated_bytes: u64,
    pub(crate) apparent_bytes: u64,
    /// Files below a directory, with every name of a hard-linked file.
    pub(crate) file_count: u32,
    /// Whether everything below could be read.
    pub(crate) complete: bool,
}

/// What the walker found.
pub(crate) struct Reference {
    /// Every entry by its path, the root included.
    pub(crate) entries: BTreeMap<PathBuf, Measured>,
    /// Directories that could not be read completely.
    pub(crate) unreadable: BTreeSet<PathBuf>,
}

pub(crate) fn walk(root: &Path) -> Reference {
    let mut found = vec![(root.to_path_buf(), Entry::read(root).unwrap())];
    let mut unreadable = BTreeSet::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let Ok(names) = fs::read_dir(&directory) else {
            unreadable.insert(directory);
            continue;
        };
        for name in names {
            let entry = name.and_then(|name| Ok((name.path(), Entry::from(&name.metadata()?))));
            let Ok((path, entry)) = entry else {
                unreadable.insert(directory.clone());
                continue;
            };
            if entry.kind == Kind::Directory {
                pending.push(path.clone());
            }
            found.push((path, entry));
        }
    }

    // Sorted by path, so that the first name of a hard-linked file is the one that carries its size.
    found.sort_by(|(a, _), (b, _)| a.cmp(b));
    let mut seen = HashSet::new();
    let mut entries = BTreeMap::new();
    for (path, entry) in found {
        let is_later_name = entry.kind != Kind::Directory
            && entry.links > 1
            && !seen.insert((entry.device, entry.inode));
        let (allocated_bytes, apparent_bytes) = if is_later_name {
            (0, 0)
        } else {
            (entry.allocated_bytes, entry.apparent_bytes)
        };
        let measured = Measured {
            kind: entry.kind,
            allocated_bytes,
            apparent_bytes,
            file_count: 0,
            complete: true,
        };
        entries.insert(path, measured);
    }

    // Add every entry's own size to all directories above it. The own sizes are copied first, since
    // the loop changes those of the directories.
    let own: Vec<_> = entries
        .iter()
        .map(|(path, entry)| (path.clone(), entry.clone()))
        .collect();
    for (path, entry) in own {
        for above in path.ancestors().skip(1) {
            let Some(directory) = entries.get_mut(above) else {
                break;
            };
            directory.allocated_bytes += entry.allocated_bytes;
            directory.apparent_bytes += entry.apparent_bytes;
            directory.file_count += u32::from(entry.kind != Kind::Directory);
        }
    }
    for path in &unreadable {
        for incomplete in path.ancestors() {
            let Some(directory) = entries.get_mut(incomplete) else {
                break;
            };
            directory.complete = false;
        }
    }

    Reference {
        entries,
        unreadable,
    }
}
