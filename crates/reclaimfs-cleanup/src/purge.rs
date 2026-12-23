//! Removes items from the trash for good. Only those that `ReclaimFS` moved there (S7).

use std::collections::{HashMap, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use reclaimfs_core::detect::Reclaimable;
use reclaimfs_core::plan::LeftOut;
use reclaimfs_core::scan::can_share_blocks;
use reclaimfs_core::store::journal::{Action, ItemId};
use rustix::fs::{FileType, OFlags};

use crate::checks::Held;
use crate::fingerprint::names_in;
use crate::handles::{Identity, Mounts, open_in, open_parent};
use crate::history::{Left, left};
use crate::preview::{Prepared, Preview, Way};
use crate::run::{Miss, Step, Tools, check, failed, journal_start};
use crate::{Checked, Cleaner, CleanupError, act, compare, restore};

/// How many directories are open at most while a tree is walked. A tree can be deeper than the number
/// of files that a process may open.
const OPEN_DIRECTORIES: usize = 64;

/// The filesystems whose mounts can share their free space.
const POOLED: [&str; 3] = ["btrfs", "bcachefs", "zfs"];

/// The longest wait for space that a filesystem gives back late.
const SETTLE_LIMIT: Duration = Duration::from_secs(2);

pub(crate) fn preview(cleaner: &Cleaner, ids: &[ItemId]) -> Result<Preview, CleanupError> {
    let mut preview = restore::of_trashed(cleaner, ids, Action::Purge, |_| Ok((Way::Purge, None)))?;
    let mounts = Mounts::read()?;
    let mut total = Amount::default();
    let mut can_be_less = false;
    for mut item in std::mem::take(&mut preview.items) {
        let found = stays_is_there(&mounts, &item).and_then(|()| measure(&mounts, &item.source));
        match found {
            Ok(amount) => {
                item.shown.allocated_bytes = amount.allocated_bytes();
                item.shown.reclaimable = Reclaimable::Exact(amount.freed_bytes());
                // Nothing here knows how much of it is compressed or used by other files as well.
                let mount = mounts.of(&item.source);
                if can_share_blocks(mount.map(|mount| mount.file_system.as_str())) {
                    item.shown.reclaimable = item.shown.reclaimable.at_most();
                    can_be_less = true;
                }
                total.add_all(&amount);
                preview.items.push(item);
            }
            Err(reason) => preview.left_out.push(LeftOut {
                path: item.entry.path.clone(),
                allocated_bytes: item.entry.allocated_bytes,
                reasons: vec![reason],
            }),
        }
    }
    let bytes = |item: &Prepared| item.shown.reclaimable.bytes();
    preview
        .items
        .sort_by_key(|item| std::cmp::Reverse(bytes(item)));
    preview.reclaimable = Reclaimable::Exact(total.freed_bytes());
    if can_be_less {
        preview.reclaimable = preview.reclaimable.at_most();
    }
    Ok(preview)
}

/// Whether the copy that stayed is still there with the same length, for a duplicate. If not, the one in
/// the trash may be the last.
fn stays_is_there(mounts: &Mounts, item: &Prepared) -> Checked<()> {
    let Some(stays) = &item.entry.stays else {
        return Ok(());
    };
    let gone = "The copy that stayed is gone or cannot be reached, so this one may be the last. Put it \
                back instead.";
    let (parent, name) = open_parent(mounts, stays).map_err(|_| gone)?;
    let found = Identity::of(&parent, name).map_err(|_| gone)?;
    if found.kind != FileType::RegularFile {
        return Err(gone.to_owned());
    }
    if found.length != item.identity.length {
        return Err(
            "The copy that stayed has another length now, so this one may be the last. \
                    Put it back instead."
                .to_owned(),
        );
    }
    Ok(())
}

/// A copy of the same length can still have been edited. Its content is compared before the last other
/// one is removed.
fn compare_with_stays(tools: &Tools<'_>, held: &Held, item: &Prepared) -> Checked<()> {
    let Some(stays) = &item.entry.stays else {
        return Ok(());
    };
    compare::with_stays(
        &tools.mounts,
        held,
        &item.source,
        stays,
        &tools.items,
        tools.cancel,
    )
    .map_err(|reason| {
        if tools.cancel.is_cancelled() {
            reason
        } else {
            format!("{reason} This one may be the last, so put it back instead.")
        }
    })
}

/// Removes one item with everything in it. Cancelling does not stop this: an item is finished (S12).
pub(crate) fn carry_out(tools: &mut Tools<'_>, id: ItemId, item: &Prepared) -> Result<(), Miss> {
    still_in_trash(tools, item)?;
    let held = check(tools, item)?;
    let (_, name) = crate::split(&item.source)?;
    compare_with_stays(tools, &held, item)?;
    // What can be seen to fail is refused before the first removal.
    if measure(&tools.mounts, &item.source)?.has_foreign_folder {
        return Err(Miss::Skipped(
            "A folder in it belongs to another user, so it cannot be removed as a whole."
                .to_owned(),
        ));
    }
    journal_start(tools, id, &item.source)?;

    let mut removed = 0_u64;
    let at = tools.at;
    let outcome = walk(&held.parent, name, &held.identity, |found| {
        match found {
            Found::Entered(directory, identity) => {
                // Only inside the trash, and `measure` has seen that they are all the user's.
                if identity.mode & 0o700 != 0o700 {
                    act::make_writable(directory)?;
                }
                return Ok(());
            }
            Found::File(directory, name, _) => act::remove_file(directory, name)?,
            Found::Left(directory, name) => act::remove_directory(directory, name)?,
        }
        removed += 1;
        if removed == 1 {
            at(Step::Moved);
        }
        Ok(())
    });
    if let Err(error) = outcome {
        return Err(match removed {
            0 => failed(Action::Purge, &error),
            _ => Miss::Failed(partly(tools, item, &error)),
        });
    }
    act::sync(&held.parent).map_err(|error| {
        Miss::Unsure(format!(
            "It was removed, but the disk did not confirm that: {error}."
        ))
    })?;
    restore::remove_info(tools, item, name);
    (tools.at)(Step::Synced);
    Ok(())
}

/// S7 again: since the preview, another run may have put it back or removed it.
fn still_in_trash(tools: &Tools<'_>, item: &Prepared) -> Checked<()> {
    let unknown = "The journal does not say that it is in the trash.";
    let origin = item.entry.origin.ok_or(unknown)?;
    let later = tools
        .journal
        .journal_items_from(origin)
        .map_err(|_| unknown)?;
    match left(&later) {
        Left::Whole | Left::Partly { .. } => Ok(()),
        Left::UnderWay | Left::Restored | Left::Purged => {
            Err("It is not in the trash any more, or another removal of it is open.".to_owned())
        }
    }
}

/// What to say after a removal that stopped halfway.
fn partly(tools: &Tools<'_>, item: &Prepared, error: &io::Error) -> String {
    let rest = match measure(&tools.mounts, &item.source) {
        Ok(amount) => format!("{} files and folders are left in the trash", amount.entries),
        Err(_) => "How much is left in the trash could not be found out".to_owned(),
    };
    format!("Only a part of it was removed: {error}. {rest}. You can remove it again.")
}

/// What is there of an item.
#[derive(Debug, Default)]
pub(crate) struct Amount {
    /// Disk space of everything that has a single name.
    single_bytes: u64,
    /// The files with several names, by device and inode.
    linked: HashMap<((u32, u32), u64), Linked>,
    /// Files and folders, the item included.
    pub(crate) entries: u64,
    /// The last change of anything that is not a directory and has a single name. Removing changes
    /// that time of directories and of files with several names.
    newest_change_ns: i128,
    /// Whether a directory in it belongs to somebody else.
    has_foreign_folder: bool,
}

#[derive(Debug, Clone, Copy)]
struct Linked {
    bytes: u64,
    names: u32,
    found: u32,
}

impl Amount {
    fn add(&mut self, identity: &Identity) {
        self.entries += 1;
        if identity.is_directory() {
            self.has_foreign_folder |= identity.owner != rustix::process::geteuid().as_raw();
        } else if identity.names > 1 {
            let key = (identity.device, identity.inode);
            let file = self.linked.entry(key).or_insert(Linked {
                bytes: identity.allocated_bytes,
                names: identity.names,
                found: 0,
            });
            file.found += 1;
            return;
        } else {
            self.newest_change_ns = self.newest_change_ns.max(identity.changed_ns);
        }
        self.single_bytes = self.single_bytes.saturating_add(identity.allocated_bytes);
    }

    /// For items that are removed together: a file with names in several of them comes back.
    fn add_all(&mut self, other: &Self) {
        self.single_bytes = self.single_bytes.saturating_add(other.single_bytes);
        for (key, file) in &other.linked {
            self.linked
                .entry(*key)
                .and_modify(|known| known.found += file.found)
                .or_insert(*file);
        }
    }

    /// Disk space in use. A file with several names counts once.
    pub(crate) fn allocated_bytes(&self) -> u64 {
        let linked = self.linked.values().map(|file| file.bytes);
        linked.fold(self.single_bytes, u64::saturating_add)
    }

    /// What the filesystem gets back: not the files that have another name elsewhere.
    fn freed_bytes(&self) -> u64 {
        let gone = self.linked.values().filter(|file| file.found >= file.names);
        gone.map(|file| file.bytes)
            .fold(self.single_bytes, u64::saturating_add)
    }

    /// Whether something in it was changed after this time in Unix seconds.
    pub(crate) fn changed_after(&self, seconds: i64) -> bool {
        self.newest_change_ns >= (i128::from(seconds) + 1) * 1_000_000_000
    }
}

/// Counts what is at a path. Changes nothing.
pub(crate) fn measure(mounts: &Mounts, path: &Path) -> Checked<Amount> {
    let (parent, name) = open_parent(mounts, path)?;
    let mut amount = Amount::default();
    let mut count = || -> io::Result<()> {
        let identity = Identity::of(&parent, name)?;
        walk(&parent, name, &identity, |found| {
            match found {
                Found::Entered(_, identity) | Found::File(_, _, identity) => amount.add(identity),
                Found::Left(..) => {}
            }
            Ok(())
        })
    };
    count().map_err(|error| format!("Not everything in it can be read: {error}."))?;
    Ok(amount)
}

/// What [`walk`] comes across.
enum Found<'a> {
    /// A directory, before anything in it.
    Entered(&'a OwnedFd, &'a Identity),
    /// Anything else, as a name in an open directory.
    File(&'a OwnedFd, &'a OsStr, &'a Identity),
    /// A directory again, after everything in it, as a name in the one around it.
    Left(&'a OwnedFd, &'a OsStr),
}

/// A directory on the way down, and what is still to do in it.
struct Level {
    name: OsString,
    identity: Identity,
    names: Vec<OsString>,
}

/// Goes through what is at a name, deepest first, through handles only. It never follows a symlink and
/// never leaves the filesystem and the mount of the item (S6). Without recursion, and with a limited
/// number of open directories: those further up are opened again on the way back.
fn walk(
    parent: &OwnedFd,
    name: &OsStr,
    item: &Identity,
    mut visit: impl FnMut(Found<'_>) -> io::Result<()>,
) -> io::Result<()> {
    if !item.is_directory() {
        return visit(Found::File(parent, name, item));
    }
    let mut levels: Vec<Level> = Vec::new();
    // The handles of the deepest levels, the deepest one last.
    let mut open: VecDeque<OwnedFd> = VecDeque::new();
    let mut next = Some((name.to_owned(), *item));
    loop {
        if let Some((name, identity)) = next.take() {
            let around = open.back().unwrap_or(parent);
            let directory = open_same(around, &name, &identity)?;
            visit(Found::Entered(&directory, &identity))?;
            levels.push(Level {
                name,
                identity,
                names: names_in(&directory)?,
            });
            keep(&mut open, directory);
        }
        let Some(level) = levels.last_mut() else {
            return Ok(());
        };
        if open.is_empty() {
            reopen(parent, &levels, &mut open)?;
            continue;
        }
        let Some(directory) = open.back() else {
            continue;
        };
        if let Some(name) = level.names.pop() {
            let identity = Identity::of(directory, &name)?;
            if identity.mount != item.mount || identity.device != item.device {
                return Err(io::Error::other("something else is mounted in it"));
            }
            if identity.is_directory() {
                next = Some((name, identity));
            } else {
                visit(Found::File(directory, &name, &identity))?;
            }
        } else if let Some(done) = levels.pop() {
            open.pop_back();
            if open.is_empty() {
                reopen(parent, &levels, &mut open)?;
            }
            visit(Found::Left(open.back().unwrap_or(parent), &done.name))?;
        }
    }
}

fn keep(open: &mut VecDeque<OwnedFd>, directory: OwnedFd) {
    open.push_back(directory);
    if open.len() > OPEN_DIRECTORIES {
        open.pop_front();
    }
}

/// Opens the levels again from the top, and keeps the handles of the deepest ones.
fn reopen(parent: &OwnedFd, levels: &[Level], open: &mut VecDeque<OwnedFd>) -> io::Result<()> {
    for level in levels {
        let around = open.back().unwrap_or(parent);
        let directory = open_same(around, &level.name, &level.identity)?;
        keep(open, directory);
    }
    Ok(())
}

/// Opens a directory, if it is still the one that was looked at.
fn open_same(around: &OwnedFd, name: &OsStr, expected: &Identity) -> io::Result<OwnedFd> {
    let directory = open_in(around, name, OFlags::DIRECTORY)?;
    let found = Identity::of_open(&directory)?;
    if (found.mount, found.device, found.inode) == (expected.mount, expected.device, expected.inode)
    {
        Ok(directory)
    } else {
        Err(io::Error::other("it changed while it was being looked at"))
    }
}

/// The free space of the volumes that a run touches.
pub(crate) struct FreeSpace(Vec<Volume>);

/// A directory on a volume, and the free space there before the run. `None` if the volume did not say.
struct Volume {
    directory: PathBuf,
    before: Option<u64>,
}

impl FreeSpace {
    pub(crate) fn before(items: &[Prepared]) -> Self {
        let mounts = Mounts::read().ok();
        let mut volumes = Vec::new();
        let mut devices = Vec::new();
        let mut pools = Vec::new();
        for item in items {
            let Some(directory) = item.source.parent() else {
                continue;
            };
            if devices.contains(&item.identity.device) {
                continue;
            }
            devices.push(item.identity.device);
            sync_volume(directory);
            let is_pooled = mounts
                .as_ref()
                .and_then(|mounts| mounts.of(directory))
                .is_some_and(|mount| POOLED.contains(&mount.file_system.as_str()));
            // Subvolumes and datasets of one pool have their own device numbers and the same free
            // space, which must not be counted twice.
            if is_pooled && let Ok(found) = rustix::fs::statvfs(directory) {
                let pool = (found.f_blocks, found.f_bfree);
                if pools.contains(&pool) {
                    continue;
                }
                pools.push(pool);
            }
            volumes.push(Volume {
                directory: directory.to_path_buf(),
                before: free_bytes(directory),
            });
        }
        Self(volumes)
    }

    /// By how much it has grown. `None` if a volume does not say.
    pub(crate) fn after(&self) -> Option<u64> {
        for volume in &self.0 {
            sync_volume(&volume.directory);
        }
        // Some filesystems give space back later, so wait while the number still grows.
        let start = Instant::now();
        let mut grown = self.grown()?;
        let mut unchanged = 0;
        while unchanged < 2 && start.elapsed() < SETTLE_LIMIT {
            sleep(Duration::from_millis(100));
            let now = self.grown()?;
            unchanged = if now > grown { 0 } else { unchanged + 1 };
            grown = grown.max(now);
        }
        Some(grown)
    }

    fn grown(&self) -> Option<u64> {
        self.0.iter().try_fold(0_u64, |sum, volume| {
            let grown = free_bytes(&volume.directory)?.saturating_sub(volume.before?);
            Some(sum.saturating_add(grown))
        })
    }
}

/// Writes out what is only in memory, so that the free space counts it. If that fails, the number is
/// only less exact.
fn sync_volume(directory: &Path) {
    if let Ok(directory) = File::open(directory) {
        let _ = rustix::fs::syncfs(directory);
    }
}

fn free_bytes(directory: &Path) -> Option<u64> {
    let found = rustix::fs::statvfs(directory).ok()?;
    Some(found.f_bfree.saturating_mul(found.f_frsize))
}
