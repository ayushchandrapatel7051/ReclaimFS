//! Removes items from the trash for good. Only those that `ReclaimFS` moved there (S7).

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use reclaimfs_core::detect::{Reclaimable, programs_using};
use reclaimfs_core::plan::LeftOut;
use reclaimfs_core::scan::can_share_blocks;
use reclaimfs_core::store::journal::{Action, ItemId};
use rustix::fs::{FileType, OFlags};

use crate::checks::Held;
use crate::fingerprint::names_in;
use crate::handles::{Identity, Mounts, open_directory, open_in, open_parent};
use crate::history::{Left, left};
use crate::preview::{Prepared, Preview, Way};
use crate::run::{Miss, Step, Tools, check, failed, journal_failed, journal_start};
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
    let origin = item
        .entry
        .origin
        .ok_or_else(|| "It is not in the journal.".to_owned())?;
    // Before the comparison with the preview: what comes after this is not known and stays, and what
    // came before it does not pass the comparison.
    let known = Known::of(&tools.mounts, &item.source)?;
    let held = check(tools, item)?;
    let (_, name) = crate::split(&item.source)?;
    not_in_use(&item.source)?;
    compare_with_stays(tools, &held, item)?;
    // What can be seen to fail is refused before the first removal.
    if measure(&tools.mounts, &item.source)?.has_foreign_folder {
        return Err(Miss::Skipped(
            "A folder in it belongs to another user, so it cannot be removed as a whole."
                .to_owned(),
        ));
    }
    tools
        .journal
        .remember_contents(origin, &known.write())
        .map_err(|error| Miss::Stop(journal_failed(&error)))?;
    journal_start(tools, id, &item.source)?;

    let mut removed = 0_u64;
    let mut is_touched = false;
    let at = tools.at;
    let files = Identity::of_open(&held.parent).map_err(|error| failed(Action::Purge, &error))?;
    let (path_of_files, _) = crate::split(&item.source)?;
    let outcome = walk(&held.parent, name, &held.identity, |found| {
        // Somebody can take something out of the trash meanwhile, or move the trash as a whole. An open
        // folder goes with it.
        found.place().is_still_in(&held.identity, &files)?;
        is_still_at(&tools.mounts, path_of_files, &files)?;
        match found {
            Found::Entered(place, name, identity) => {
                known.check(name, identity)?;
                // Only inside the trash, and `measure` has seen that they are all the user's.
                if identity.mode & 0o700 != 0o700 {
                    act::make_writable(place.directory)?;
                    is_touched = true;
                }
                return Ok(());
            }
            Found::File(place, name, identity) => {
                let current = Identity::of(place.directory, name)?;
                if !current.is_same_place(identity) || !current.is_unchanged(identity) {
                    return Err(io::Error::other("the file changed before removal"));
                }
                known.check(name, &current)?;
                act::remove_file(place.directory, name)?;
            }
            Found::Left(place, name, identity) => {
                // Removing children changes the directory's length and times.
                let current = Identity::of(place.directory, name)?;
                if !current.is_directory() || !current.is_same_place(identity) {
                    return Err(io::Error::other("the folder changed before removal"));
                }
                known.check(name, &current)?;
                act::remove_directory(place.directory, name)?;
            }
        }
        is_touched = true;
        removed += 1;
        if removed == 1 {
            at(Step::Moved);
        }
        Ok(())
    });
    if let Err(error) = outcome {
        return Err(match failed(Action::Purge, &error) {
            Miss::Failed(reason) if !is_touched => Miss::Skipped(reason),
            _ if removed > 0 => Miss::Failed(partly(tools, item, &known, &error)),
            miss => miss,
        });
    }
    act::sync(&held.parent).map_err(|error| {
        Miss::Unsure(format!(
            "It was removed, but the disk did not confirm that: {error}."
        ))
    })?;
    restore::remove_info(tools, item, name);
    let _ = tools.journal.forget_contents(origin);
    (tools.at)(Step::Synced);
    Ok(())
}

/// Fails if the folder that was at a path when the removal began is not there any more.
fn is_still_at(mounts: &Mounts, path: &Path, expected: &Identity) -> io::Result<()> {
    let is_there = open_directory(mounts, path)
        .and_then(Identity::of_open)
        .is_ok_and(|now| now.is_same_place(expected));
    if is_there {
        Ok(())
    } else {
        Err(io::Error::other("the trash was moved away meanwhile"))
    }
}

/// Somebody can have opened it in the trash, or a program has been using it since before the move.
fn not_in_use(source: &Path) -> Checked<()> {
    match programs_using(source) {
        None => Err("It cannot be checked whether a program uses it.".to_owned()),
        Some(programs) if programs.is_empty() => Ok(()),
        Some(programs) => Err(format!(
            "A running program uses it: {}. Close it first.",
            programs.join(", ")
        )),
    }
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
        Left::Whole | Left::Partly => Ok(()),
        Left::UnderWay | Left::Restored | Left::Purged => {
            Err("It is not in the trash any more, or another removal of it is open.".to_owned())
        }
    }
}

/// What to say after a removal that stopped halfway.
fn partly(tools: &Tools<'_>, item: &Prepared, known: &Known, error: &io::Error) -> String {
    let rest = match measure(&tools.mounts, &item.source) {
        Ok(amount) => {
            let next = if check_known(&tools.mounts, &item.source, known).is_ok() {
                "You can remove it again."
            } else {
                "Take out what is new or has changed, in the trash of your desktop. Then you can \
                 remove the rest."
            };
            format!(
                "{} files and folders are left in the trash. {next}",
                amount.entries
            )
        }
        Err(_) => "What is left of it in the trash could not be looked at.".to_owned(),
    };
    format!("Only a part of it was removed: {error}. {rest}")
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
        }
        self.single_bytes = self.single_bytes.saturating_add(identity.allocated_bytes);
    }

    /// For items that are removed together: a file with names in several of them comes back.
    pub(crate) fn add_all(&mut self, other: &Self) {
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
}

/// Everything that was in an item when its removal began. Only that may be removed, however long it
/// takes and however often it is tried. The names do not matter: moving a file sets the time of its last
/// change, so one that was moved within the item is not known any more either.
#[derive(Debug)]
pub(crate) struct Known(HashSet<u64>);

impl Known {
    fn of(mounts: &Mounts, path: &Path) -> Checked<Self> {
        let mut known = HashSet::new();
        look(mounts, path, |found| {
            if let Found::Entered(_, _, identity) | Found::File(_, _, identity) = found {
                known.insert(if identity.names > 1 {
                    Self::without_change(identity)
                } else {
                    Self::with_change(identity)
                });
            }
            Ok(())
        })?;
        Ok(Self(known))
    }

    /// Fails if this was not there, or is not as it was.
    fn check(&self, name: &OsStr, identity: &Identity) -> io::Result<()> {
        // A file that had several names may have one left, so both are asked for.
        if self.0.contains(&Self::with_change(identity))
            || self.0.contains(&Self::without_change(identity))
        {
            return Ok(());
        }
        Err(io::Error::other(format!(
            "{} is new in it or has changed",
            name.display()
        )))
    }

    /// Removing one name of a file changes the time of the last change for its other names. The removal
    /// also changes the times and the length of the directories that it works in, but what is in them is
    /// asked about one by one.
    fn without_change(identity: &Identity) -> u64 {
        if identity.is_directory() {
            Self::hash(identity, 0, 0, 0)
        } else {
            Self::hash(identity, identity.length, identity.modified_ns, 0)
        }
    }

    fn with_change(identity: &Identity) -> u64 {
        if identity.is_directory() {
            Self::without_change(identity)
        } else {
            Self::hash(
                identity,
                identity.length,
                identity.modified_ns,
                identity.changed_ns,
            )
        }
    }

    /// It has to give the same number in later versions, because the journal holds it.
    fn hash(identity: &Identity, length: u64, modified_ns: i128, changed_ns: i128) -> u64 {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&identity.kind.as_raw_mode().to_le_bytes());
        hasher.update(&identity.inode.to_le_bytes());
        hasher.update(&length.to_le_bytes());
        hasher.update(&modified_ns.to_le_bytes());
        hasher.update(&changed_ns.to_le_bytes());
        let mut start = [0; 8];
        hasher.finalize_xof().fill(&mut start);
        u64::from_le_bytes(start)
    }

    /// For the journal.
    fn write(&self) -> Vec<u8> {
        self.0.iter().flat_map(|hash| hash.to_le_bytes()).collect()
    }

    pub(crate) fn read(entries: &[u8]) -> Option<Self> {
        let (hashes, rest) = entries.as_chunks::<8>();
        let hashes = hashes.iter().map(|&hash| u64::from_le_bytes(hash));
        rest.is_empty().then(|| Self(hashes.collect()))
    }
}

/// Whether everything that a removal has left was there when it began.
pub(crate) fn check_known(mounts: &Mounts, path: &Path, known: &Known) -> Checked<()> {
    let mut stranger = None;
    let looked = look(mounts, path, |found| {
        if let Found::Entered(_, name, identity) | Found::File(_, name, identity) = found
            && let Err(error) = known.check(name, identity)
        {
            stranger = Some(name.to_owned());
            return Err(error);
        }
        Ok(())
    });
    match stranger {
        Some(name) => Err(format!(
            "A part of it was removed, and {} came into it or was changed after that. Take it out in \
             the trash of your desktop if you need it.",
            name.display()
        )),
        None => looked,
    }
}

/// Whether what is at a path is certainly something else than what a removal has left: it holds files,
/// and none of them was there when the removal began. A folder alone says nothing, because a new one can
/// get the number of one that was removed.
pub(crate) fn is_something_else(mounts: &Mounts, path: &Path, known: &Known) -> bool {
    let (mut has_files, mut has_known) = (false, false);
    let looked = look(mounts, path, |found| {
        if let Found::File(_, name, identity) = found {
            has_files = true;
            has_known = known.check(name, identity).is_ok();
        }
        if has_known {
            // One is enough, so the rest is not looked at.
            return Err(io::Error::other("it is known"));
        }
        Ok(())
    });
    looked.is_ok() && has_files && !has_known
}

/// Counts what is at a path. Changes nothing.
fn measure(mounts: &Mounts, path: &Path) -> Checked<Amount> {
    let (parent, name) = open_parent(mounts, path)?;
    Identity::of(&parent, name)
        .and_then(|identity| measure_at(&parent, name, &identity))
        .map_err(|error| format!("Not everything in it can be read: {error}."))
}

/// Count through the same open directory that was used to identify a trash item.
pub(crate) fn measure_at(parent: &OwnedFd, name: &OsStr, item: &Identity) -> io::Result<Amount> {
    let mut amount = Amount::default();
    walk(parent, name, item, |found| {
        if let Found::Entered(_, _, identity) | Found::File(_, _, identity) = found {
            amount.add(identity);
        }
        Ok(())
    })?;
    Ok(amount)
}

/// Goes through what is at a path. Changes nothing.
fn look(
    mounts: &Mounts,
    path: &Path,
    visit: impl FnMut(Found<'_>) -> io::Result<()>,
) -> Checked<()> {
    let (parent, name) = open_parent(mounts, path)?;
    Identity::of(&parent, name)
        .and_then(|identity| walk(&parent, name, &identity, visit))
        .map_err(|error| format!("Not everything in it can be read: {error}."))
}

/// What [`walk`] comes across.
enum Found<'a> {
    /// A directory that is open now, before anything in it, with its name.
    Entered(Place<'a>, &'a OsStr, &'a Identity),
    /// Anything else, as a name in an open directory.
    File(Place<'a>, &'a OsStr, &'a Identity),
    /// A directory again, after everything in it, as a name in the one around it.
    Left(Place<'a>, &'a OsStr, &'a Identity),
}

impl<'a> Found<'a> {
    fn place(&self) -> Place<'a> {
        match self {
            Self::Entered(place, ..) | Self::File(place, ..) | Self::Left(place, ..) => *place,
        }
    }
}

/// An open directory.
#[derive(Clone, Copy)]
struct Place<'a> {
    directory: &'a OwnedFd,
    /// How far it is below the one that the item is in. That one itself is at 0, and the item at 1.
    depth: usize,
}

impl<'a> Place<'a> {
    fn at(directory: &'a OwnedFd, depth: usize) -> Self {
        Self { directory, depth }
    }

    /// Fails if it was moved out of the item, or the item out of the folder that it was in. An open
    /// directory stays open wherever it goes, and what is removed through it goes there.
    fn is_still_in(self, item: &Identity, around: &Identity) -> io::Result<()> {
        let is_at = |above: usize, expected: &Identity| {
            Ok::<_, io::Error>(Identity::above(self.directory, above)?.is_same_place(expected))
        };
        if self.depth == 0 || (is_at(self.depth - 1, item)? && is_at(self.depth, around)?) {
            Ok(())
        } else {
            Err(io::Error::other(
                "a folder in it was taken out while it was being removed",
            ))
        }
    }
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
        return visit(Found::File(Place::at(parent, 0), name, item));
    }
    let mut levels: Vec<Level> = Vec::new();
    // The handles of the deepest levels, the deepest one last.
    let mut open: VecDeque<OwnedFd> = VecDeque::new();
    let mut next = Some((name.to_owned(), *item));
    loop {
        if let Some((name, identity)) = next.take() {
            let around = open.back().unwrap_or(parent);
            let directory = open_same(around, &name, &identity)?;
            visit(Found::Entered(
                Place::at(&directory, levels.len() + 1),
                &name,
                &identity,
            ))?;
            levels.push(Level {
                name,
                identity,
                names: names_in(&directory)?,
            });
            keep(&mut open, directory);
        }
        let depth = levels.len();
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
            let identity = Identity::of(directory, &name).map_err(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    let text = format!(
                        "{} was taken out while it was being removed",
                        name.display()
                    );
                    io::Error::new(error.kind(), text)
                } else {
                    error
                }
            })?;
            if identity.mount != item.mount || identity.device != item.device {
                return Err(io::Error::other("something else is mounted in it"));
            }
            if identity.is_directory() {
                next = Some((name, identity));
            } else {
                visit(Found::File(Place::at(directory, depth), &name, &identity))?;
            }
        } else if let Some(done) = levels.pop() {
            // Keep the directory open until the visitor returns so its inode cannot be reused.
            let _finished = open.pop_back();
            if open.is_empty() {
                reopen(parent, &levels, &mut open)?;
            }
            let around = open.back().unwrap_or(parent);
            visit(Found::Left(
                Place::at(around, levels.len()),
                &done.name,
                &done.identity,
            ))?;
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
    if found.is_same_place(expected) {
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
