//! Reaches files through open directories instead of paths, and says exactly what is there.

use std::ffi::OsStr;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Component, Path, PathBuf};

use reclaimfs_core::volumes::{self, MountPoint};
use rustix::fs::{AtFlags, FileType, Mode, OFlags, ResolveFlags, StatxFlags};
use rustix::io::Errno;

use crate::{Checked, CleanupError};

/// What is mounted, at one moment.
#[derive(Debug)]
pub(crate) struct Mounts(Vec<MountPoint>);

impl Mounts {
    pub(crate) fn read() -> Result<Self, CleanupError> {
        volumes::mount_points()
            .map(Self)
            .map_err(|error| CleanupError::Mounts(io::Error::other(error)))
    }

    /// The mount that a path is on: the deepest one above it, and of several there the last one, which
    /// covers the others.
    pub(crate) fn of(&self, path: &Path) -> Option<&MountPoint> {
        let around = self
            .0
            .iter()
            .filter(|mount| path.starts_with(&mount.target));
        around.max_by_key(|mount| mount.target.as_os_str().len())
    }

    /// Whether something is mounted at this path or below it.
    pub(crate) fn any_in(&self, path: &Path) -> bool {
        self.0.iter().any(|mount| mount.target.starts_with(path))
    }

    /// Check the open trash itself. A path could now lead to a different volume.
    pub(crate) fn volume_of(&self, directory: &OwnedFd) -> Option<String> {
        let id = Identity::of_open(directory).ok()?.mount;
        let mount = self.0.iter().find(|mount| mount.id == id)?;
        volumes::lasting_key_of_open(directory, &mount.file_system)
    }

    pub(crate) fn check_volume(&self, directory: &OwnedFd, expected: &str) -> Checked<()> {
        if self.volume_of(directory).as_deref() == Some(expected) {
            Ok(())
        } else {
            Err(
                "The volume that holds its trash cannot be verified. Check that it is mounted."
                    .to_owned(),
            )
        }
    }
}

/// Nothing below the directory that is named may lead elsewhere: not `..`, a symlink or a mount.
const STAY: ResolveFlags = ResolveFlags::BENEATH
    .union(ResolveFlags::NO_SYMLINKS)
    .union(ResolveFlags::NO_XDEV);

/// For the way up from a directory, which leaves it by design.
const UP: ResolveFlags = ResolveFlags::NO_SYMLINKS.union(ResolveFlags::NO_XDEV);

/// How much of a path the kernel is given at once. It refuses 4096 bytes and more, and folders can lie
/// deeper than that.
const PATH_PIECE: usize = 4000;

/// Opens a directory by its path, from the top of its mount down. Fails if there is a symlink on the way
/// or if something else is mounted there than in the list (S6).
#[expect(
    clippy::disallowed_methods,
    reason = "opens a directory only to read it"
)]
pub(crate) fn open_directory(mounts: &Mounts, path: &Path) -> io::Result<OwnedFd> {
    if !path.is_absolute() || path.components().any(|part| part == Component::ParentDir) {
        return Err(io::Error::other("its path is not a plain one"));
    }
    let no_volume = || io::Error::other("it is on no known volume");
    let mount = mounts.of(path).ok_or_else(no_volume)?;
    let inside = path.strip_prefix(&mount.target).map_err(|_| no_volume())?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let root = rustix::fs::open("/", flags, Mode::empty())?;
    // The way to the mount point crosses other mounts, but no symlink either.
    let to_top = mount.target.strip_prefix("/").map_err(|_| no_volume())?;
    let to_top_stays = ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS;
    let top = open_below(&root, to_top, OFlags::DIRECTORY, to_top_stays)?;
    // The list was read earlier. Since then something can have been mounted over this place, or it
    // can lie below something that hides it.
    if Identity::of_open(&top)?.mount != mount.id {
        return Err(io::Error::other("what is mounted there has changed"));
    }
    open_below(&top, inside, OFlags::DIRECTORY, STAY)
}

/// Opens an entry of an open directory to read it. A symlink is not followed, and a pipe does not block.
pub(crate) fn open_in(directory: impl AsFd, name: &OsStr, extra: OFlags) -> io::Result<OwnedFd> {
    open_to_read(directory, name.as_ref(), extra, STAY)
}

/// The same for a path below the directory, of any length. An empty path opens the directory again.
pub(crate) fn open_in_tree(directory: impl AsFd, path: &Path) -> io::Result<OwnedFd> {
    open_below(directory, path, OFlags::DIRECTORY, STAY)
}

fn open_below(
    directory: impl AsFd,
    path: &Path,
    extra: OFlags,
    resolve: ResolveFlags,
) -> io::Result<OwnedFd> {
    let mut reached: Option<OwnedFd> = None;
    let mut piece = PathBuf::new();
    for part in path.components() {
        let length = piece.as_os_str().len() + 1 + part.as_os_str().len();
        if length > PATH_PIECE && !piece.as_os_str().is_empty() {
            let from = reached.as_ref().map_or(directory.as_fd(), AsFd::as_fd);
            reached = Some(open_to_read(from, &piece, OFlags::DIRECTORY, resolve)?);
            piece.clear();
        }
        piece.push(part);
    }
    if piece.as_os_str().is_empty() {
        piece.push(".");
    }
    let from = reached.as_ref().map_or(directory.as_fd(), AsFd::as_fd);
    open_to_read(from, &piece, extra, resolve)
}

#[expect(clippy::disallowed_methods, reason = "opens something only to read it")]
fn open_to_read(
    directory: impl AsFd,
    path: &Path,
    extra: OFlags,
    resolve: ResolveFlags,
) -> io::Result<OwnedFd> {
    let flags = extra | OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let open = |flags| rustix::fs::openat2(&directory, path, flags, Mode::empty(), resolve);
    // Without changing when it was last read, which only the owner may ask for.
    open(flags | OFlags::NOATIME)
        .or_else(|_| open(flags))
        .map_err(explain)
}

/// Says in words what an old system is missing. Without these calls nothing is opened another way.
fn explain(error: Errno) -> io::Error {
    if error == Errno::NOSYS {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "this system is too old to do it safely, Linux 5.8 or newer is needed",
        )
    } else {
        error.into()
    }
}

/// Exactly what is at a name, so that it can be recognised again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) mount: u64,
    pub(crate) device: (u32, u32),
    pub(crate) inode: u64,
    pub(crate) kind: FileType,
    pub(crate) length: u64,
    pub(crate) modified_ns: i128,
    pub(crate) changed_ns: i128,
    pub(crate) names: u32,
    pub(crate) owner: u32,
    pub(crate) group: u32,
    pub(crate) mode: u16,
    pub(crate) allocated_bytes: u64,
}

impl Identity {
    /// Looks at a name in an open directory. A symlink is not followed.
    pub(crate) fn of(directory: impl AsFd, name: &OsStr) -> io::Result<Self> {
        let flags = AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT;
        Self::read(directory, name.as_ref(), flags)
    }

    /// Looks at something that is open.
    pub(crate) fn of_open(open: impl AsFd) -> io::Result<Self> {
        Self::read(open, Path::new(""), AtFlags::EMPTY_PATH)
    }

    /// The directory that is so many levels above an open one now, wherever that has been moved to.
    pub(crate) fn above(open: impl AsFd, levels: usize) -> io::Result<Self> {
        const AT_ONCE: usize = PATH_PIECE / "../".len();
        let up = |levels: usize| PathBuf::from("../".repeat(levels));
        let mut reached: Option<OwnedFd> = None;
        let mut left = levels;
        while left > AT_ONCE {
            let from = reached.as_ref().map_or(open.as_fd(), AsFd::as_fd);
            reached = Some(open_to_read(from, &up(AT_ONCE), OFlags::DIRECTORY, UP)?);
            left -= AT_ONCE;
        }
        let from = reached.as_ref().map_or(open.as_fd(), AsFd::as_fd);
        if left == 0 {
            Self::of_open(from)
        } else {
            Self::read(from, &up(left), AtFlags::SYMLINK_NOFOLLOW)
        }
    }

    fn read(directory: impl AsFd, name: &Path, flags: AtFlags) -> io::Result<Self> {
        let wanted = StatxFlags::BASIC_STATS | StatxFlags::MNT_ID;
        let found = rustix::fs::statx(directory, name, flags, wanted).map_err(explain)?;
        if found.stx_mask & wanted.bits() != wanted.bits() {
            return Err(io::Error::other(
                "the system does not say enough about it, Linux 5.8 or newer is needed",
            ));
        }
        let ns = |seconds: i64, rest: u32| i128::from(seconds) * 1_000_000_000 + i128::from(rest);
        Ok(Self {
            mount: found.stx_mnt_id,
            device: (found.stx_dev_major, found.stx_dev_minor),
            inode: found.stx_ino,
            kind: FileType::from_raw_mode(found.stx_mode.into()),
            length: found.stx_size,
            modified_ns: ns(found.stx_mtime.tv_sec, found.stx_mtime.tv_nsec),
            changed_ns: ns(found.stx_ctime.tv_sec, found.stx_ctime.tv_nsec),
            names: found.stx_nlink,
            owner: found.stx_uid,
            group: found.stx_gid,
            mode: found.stx_mode,
            allocated_bytes: found.stx_blocks.saturating_mul(512),
        })
    }

    pub(crate) fn is_directory(&self) -> bool {
        self.kind == FileType::Directory
    }

    /// Whether it is the same inode, seen through the same mount.
    pub(crate) fn is_same_place(&self, other: &Self) -> bool {
        (self.mount, self.device, self.inode) == (other.mount, other.device, other.inode)
    }

    /// Whether nothing about it has changed. The time of the last change is left out for a file with
    /// several names, because removing one of them changes that time for all.
    pub(crate) fn is_unchanged(&self, before: &Self) -> bool {
        let has_several_names = !self.is_directory() && (self.names > 1 || before.names > 1);
        self.is_same_object(before) && (has_several_names || self.changed_ns == before.changed_ns)
    }

    /// Whether it is the same thing, apart from the time of the last change. Moving something sets that
    /// time, but leaves its owner and permissions alone.
    pub(crate) fn is_same_object(&self, before: &Self) -> bool {
        self.device == before.device
            && self.inode == before.inode
            && self.kind == before.kind
            && self.length == before.length
            && self.modified_ns == before.modified_ns
            && self.mode == before.mode
            && self.owner == before.owner
            && self.group == before.group
    }
}

/// Opens the directory that holds a path, and returns it with the name in it.
pub(crate) fn open_parent<'a>(mounts: &Mounts, path: &'a Path) -> Checked<(OwnedFd, &'a OsStr)> {
    let (parent, name) = crate::split(path)?;
    let directory = open_directory(mounts, parent)
        .map_err(|error| format!("The folder around it cannot be reached safely: {error}."))?;
    Ok((directory, name))
}

/// The filesystem of a path, by a name that is still the same after a restart.
pub(crate) fn volume_key(path: &Path) -> Checked<String> {
    volumes::lasting_key(path).ok_or_else(|| {
        "Its drive does not keep the same number for a file, so it could not be found again with \
         certainty later. USB sticks and cards with FAT or exFAT are like this, and so are network \
         folders."
            .to_owned()
    })
}

/// Where an item is on its mount, for messages and for choosing a trash.
pub(crate) fn top_of(mounts: &Mounts, path: &Path) -> Checked<(PathBuf, u64)> {
    let mount = mounts.of(path).ok_or("It is on no known volume.")?;
    if mount.read_only {
        return Err("Its volume is read-only.".to_owned());
    }
    Ok((mount.target.clone(), mount.id))
}

#[cfg(test)]
mod tests;
