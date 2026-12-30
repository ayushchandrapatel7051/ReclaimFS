//! A live view of a single directory. No recursion and no file contents.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

use rustix::fs::{Access, AtFlags, Dir, FileType, OFlags, StatxFlags, accessat, statx};

use crate::tree::Kind;

/// A directory entry. Only readable directories on the same mount can be opened.
#[derive(Debug)]
pub struct Child {
    /// The original bytes, even when the displayed name needs replacement characters.
    pub name: OsString,
    /// Unknown when the entry is a mount or its attributes were unavailable.
    pub kind: Option<Kind>,
    /// Modification time in Unix seconds, if known.
    pub modified: Option<i64>,
    /// A separate mount. The caller can match it against the listed local volumes.
    pub mount_id: Option<u64>,
    /// Whether a directory can be opened by this user.
    pub accessible: bool,
}

/// Check the mount again before scanning, including on a rescan.
///
/// # Errors
/// Returns an error if the volume is no longer there or cannot be verified.
pub fn check_mount(root: &Path, mount_id: u64) -> io::Result<()> {
    directory(root, mount_id).map(drop)
}

fn directory(path: &Path, mount_id: u64) -> io::Result<File> {
    let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(flags.bits().cast_signed())
        .open(path)?;
    let info = statx(&file, "", AtFlags::EMPTY_PATH, StatxFlags::MNT_ID)?;
    if !StatxFlags::from_bits_retain(info.stx_mask).contains(StatxFlags::MNT_ID)
        || info.stx_mnt_id != mount_id
    {
        return Err(io::Error::other(
            "the mount changed or cannot be verified. Refresh the drives",
        ));
    }
    Ok(file)
}

/// Read one directory relative to a listed volume. Each component is opened relative to the
/// preceding handle so even a symlink substituted while browsing cannot redirect the walk.
///
/// # Errors
/// Returns an error for an unavailable mount, a boundary, or an unreadable directory.
pub fn browse(root: &Path, mount_id: u64, relative: &Path) -> io::Result<Vec<Child>> {
    let mounts = super::mount_points().map_err(io::Error::other)?;
    let mut folder = directory(root, mount_id)?;
    let device = folder.metadata()?.dev();
    let mut path = root.to_owned();
    for component in relative.components() {
        let Component::Normal(name) = component else {
            return Err(io::Error::other("expected a folder on this volume"));
        };
        path.push(name);
        if mounts.iter().any(|mount| mount.target == path) {
            return Err(io::Error::other("this folder is a separate mount"));
        }
        let parent = PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd()));
        folder = directory(&parent.join(name), mount_id)?;
        if folder.metadata()?.dev() != device {
            return Err(io::Error::other("this folder is on another filesystem"));
        }
    }
    // Do not even stat a network mount. A server that stopped responding can block that call.
    let boundaries: HashMap<_, _> = mounts
        .iter()
        .filter(|m| m.target.parent() == Some(&path))
        .filter_map(|m| Some((m.target.file_name()?, m.id)))
        .collect();
    let mut children = Vec::new();
    for entry in Dir::read_from(&folder)? {
        let entry = entry?;
        let name = OsStr::from_bytes(entry.file_name().to_bytes());
        if name == "." || name == ".." {
            continue;
        }
        children.push(child(
            &folder,
            name,
            mount_id,
            boundaries.get(name).copied(),
        ));
    }
    children.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    Ok(children)
}

fn child(folder: &File, name: &OsStr, mount_id: u64, boundary: Option<u64>) -> Child {
    let mut result = Child {
        name: name.to_owned(),
        kind: None,
        modified: None,
        mount_id: boundary,
        accessible: false,
    };
    if boundary.is_some() {
        return result;
    }
    let flags = AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT;
    let wanted = StatxFlags::TYPE | StatxFlags::MTIME | StatxFlags::MNT_ID;
    let Ok(info) = statx(folder, name, flags, wanted) else {
        return result;
    };
    let mask = StatxFlags::from_bits_retain(info.stx_mask);
    if mask.contains(StatxFlags::MNT_ID) && info.stx_mnt_id != mount_id {
        result.mount_id = Some(info.stx_mnt_id);
        return result;
    }
    result.modified = mask
        .contains(StatxFlags::MTIME)
        .then_some(info.stx_mtime.tv_sec);
    result.kind = Some(match FileType::from_raw_mode(info.stx_mode.into()) {
        FileType::Directory => {
            result.accessible = accessat(
                folder,
                name,
                Access::READ_OK | Access::EXEC_OK,
                AtFlags::SYMLINK_NOFOLLOW,
            )
            .is_ok();
            Kind::Directory
        }
        FileType::RegularFile => Kind::File,
        FileType::Symlink => Kind::Symlink,
        _ => Kind::Other,
    });
    result
}
