//! Portable mode: a folder `reclaimfs-data` next to the program holds what `ReclaimFS` remembers.
//!
//! The settings, the database with its lock and journal, and the data of the web view lie in it. The
//! trash stays where the desktop has it, and `HOME` and the XDG folders keep their meaning.
//!
//! A folder that is there but cannot be trusted is an error. Going back to the usual place without a
//! word would leave the names of the user's files where the user does not expect them.

use std::env;
use std::ffi::OsStr;
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use rustix::fs::Access;
use rustix::io::Errno;
use thiserror::Error;

/// The name of the folder.
pub const FOLDER: &str = "reclaimfs-data";

/// Why a folder `reclaimfs-data` is not used. Nothing is read or written then.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum PortableError {
    /// It cannot be found out where the program is, or what is next to it.
    #[error("could not look for {FOLDER} next to the program: {reason}")]
    Unknown {
        /// What the system reported.
        reason: String,
    },
    /// A link, a file or something else has the name of the folder.
    #[error(
        "{} is a link or not a folder. Remove it, or make it a folder of your own",
        shown(path)
    )]
    NotAFolder {
        /// What is there.
        path: PathBuf,
    },
    /// The folder is somebody else's.
    #[error("{} belongs to another user, so it is not used", shown(path))]
    NotYours {
        /// The folder.
        path: PathBuf,
    },
    /// Somebody else could put other data in it, or another folder in its place.
    #[error(
        "other users can write to {}, so {FOLDER} is not used. Take that right away from them",
        shown(path)
    )]
    Shared {
        /// The folder that others can write to.
        path: PathBuf,
    },
}

/// The path on one line.
fn shown(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

/// The folder of portable mode for the program that is running, or `None` if there is none.
///
/// It is next to the program. For an `AppImage` that is next to the `AppImage` file.
///
/// # Errors
///
/// Returns an error if something has the name of the folder that must not be used.
pub fn folder() -> Result<Option<PathBuf>, PortableError> {
    let program = env::current_exe().map_err(|error| unknown(&error))?;
    find(
        env::var_os("APPIMAGE").as_deref(),
        env::var_os("APPDIR").as_deref(),
        &program,
        rustix::process::geteuid().as_raw(),
    )
}

/// The folder for the data of the web view in a portable folder, created if needed. `None` if it
/// cannot be written to, as on a stick that is read-only.
#[must_use]
pub fn web_folder(portable: &Path) -> Option<PathBuf> {
    let web = portable.join("web");
    match DirBuilder::new().mode(0o700).create(&web) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(_) => return None,
    }
    let is_folder = fs::symlink_metadata(&web).is_ok_and(|found| found.is_dir());
    (is_folder && rustix::fs::access(&web, Access::WRITE_OK).is_ok()).then_some(web)
}

/// The same from what the environment says. `program` has no symlinks in it.
fn find(
    appimage: Option<&OsStr>,
    appdir: Option<&OsStr>,
    program: &Path,
    user: u32,
) -> Result<Option<PathBuf>, PortableError> {
    let file = appimage_of(appimage, appdir, program);
    let Some(around) = file.as_deref().unwrap_or(program).parent() else {
        return Ok(None);
    };
    let folder = around.join(FOLDER);
    let found = match fs::symlink_metadata(&folder) {
        Ok(found) => found,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(unknown(&error)),
    };
    if !found.is_dir() {
        return Err(PortableError::NotAFolder { path: folder });
    }
    if found.uid() != user {
        return Err(PortableError::NotYours { path: folder });
    }
    if others_can_write(&folder, &found, user)? {
        return Err(PortableError::Shared { path: folder });
    }
    let outer = fs::metadata(around).map_err(|error| unknown(&error))?;
    // Root can change everything anyway. Anyone else who owns it could swap the folder.
    let is_of_another = outer.uid() != user && outer.uid() != 0;
    if is_of_another || others_can_write(around, &outer, user)? {
        return Err(PortableError::Shared {
            path: around.to_path_buf(),
        });
    }
    Ok(Some(folder))
}

/// The `AppImage` file that the running program was started from. `APPIMAGE` is inherited, for example
/// by a terminal of an editor that is an `AppImage` itself, so it counts only if the program lies in
/// `APPDIR`, where its own `AppImage` is mounted.
fn appimage_of(
    appimage: Option<&OsStr>,
    appdir: Option<&OsStr>,
    program: &Path,
) -> Option<PathBuf> {
    let appimage = Path::new(appimage?);
    let appdir = Path::new(appdir?);
    if !appimage.is_absolute() || !appdir.is_absolute() {
        return None;
    }
    let appdir = fs::canonicalize(appdir).ok()?;
    // Everything lies in `/`, so it says nothing.
    if appdir.parent().is_none() || !program.starts_with(&appdir) {
        return None;
    }
    Some(fs::canonicalize(appimage).unwrap_or_else(|_| appimage.to_path_buf()))
}

/// Whether anyone but the owner and root can write to a folder. A group counts unless it is the user's
/// own: many systems let that group write to every new folder.
fn others_can_write(path: &Path, found: &fs::Metadata, user: u32) -> Result<bool, PortableError> {
    let mode = found.mode();
    if mode & 0o002 != 0 {
        return Ok(true);
    }
    if mode & 0o020 == 0 {
        return Ok(false);
    }
    // With an access control list the group bits are the limit for more users and groups. Which of
    // them may write is not looked into here.
    match rustix::fs::getxattr(path, "system.posix_acl_access", &mut [0_u8; 0]) {
        Err(Errno::NODATA | Errno::OPNOTSUPP) => {}
        Ok(_) => return Ok(true),
        Err(error) => return Err(unknown(&error.into())),
    }
    let read = |path| fs::read_to_string(path).unwrap_or_default();
    Ok(!is_own_group(
        found.gid(),
        user,
        &read("/etc/passwd"),
        &read("/etc/group"),
    ))
}

/// Whether a group is the primary group of the user with nobody else in it. What is not in the lists
/// counts as shared, as with accounts from a network.
fn is_own_group(group: u32, user: u32, users: &str, groups: &str) -> bool {
    let number = |text: &str| text.parse::<u32>().ok();
    let mut name = None;
    // name:password:uid:gid:…
    for line in users.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        let [own, _, uid, gid, ..] = fields[..] else {
            continue;
        };
        if number(uid) == Some(user) {
            if number(gid) != Some(group) {
                return false;
            }
            name.get_or_insert(own);
        } else if number(gid) == Some(group) {
            return false;
        }
    }
    let Some(name) = name else {
        return false;
    };
    // name:password:gid:member,member
    let mut lines = groups
        .lines()
        .map(|line| line.split(':').collect::<Vec<_>>())
        .filter(|fields| fields.get(2).and_then(|gid| number(gid)) == Some(group))
        .peekable();
    lines.peek().is_some()
        && lines.all(|fields| {
            fields.get(3).is_some_and(|members| {
                members
                    .split(',')
                    .all(|member| member.is_empty() || member == name)
            })
        })
}

fn unknown(error: &io::Error) -> PortableError {
    PortableError::Unknown {
        reason: error.to_string(),
    }
}

/// A mark for this computer and this user, for the journal in a portable folder. It is a hash, because
/// `/etc/machine-id` should not be written down as it is.
///
/// <https://www.freedesktop.org/software/systemd/man/latest/machine-id.html>
pub(crate) fn computer() -> [u8; 32] {
    mark(
        &fs::read("/etc/machine-id").unwrap_or_default(),
        rustix::process::geteuid().as_raw(),
    )
}

fn mark(machine: &[u8], user: u32) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new_derive_key("reclaimfs 2026 journal computer and user");
    hasher.update(&user.to_le_bytes());
    hasher.update(machine.trim_ascii());
    *hasher.finalize().as_bytes()
}

#[cfg(test)]
mod tests;
