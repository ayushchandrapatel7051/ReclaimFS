//! What has to hold immediately before an item is touched, see `docs/SAFETY.md`.

mod acl;

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::path::Path;

use reclaimfs_core::plan::Contents;
use reclaimfs_core::scan::CancelToken;
use rustix::fs::{FileType, OFlags};

use crate::Checked;
use crate::fingerprint::{Fingerprint, look_through};
use crate::handles::{Identity, Mounts, open_in, open_parent};

/// An item whose directory is open and that was just looked at.
#[derive(Debug)]
pub(crate) struct Held {
    /// The directory that holds it.
    pub(crate) parent: OwnedFd,
    pub(crate) identity: Identity,
    pub(crate) fingerprint: Fingerprint,
    pub(crate) contents: Contents,
}

/// Looks at the item at this path, or says why it must not be touched. This does not know what was there
/// before: [`Held::compare`] says whether it has changed.
pub(crate) fn hold(mounts: &Mounts, path: &Path, cancel: &CancelToken) -> Checked<Held> {
    let (parent, name) = open_parent(mounts, path)?;
    let around = Identity::of_open(&parent)
        .map_err(|error| format!("The folder around it cannot be read: {error}."))?;
    check_parent(&parent, &around)?;
    let identity = Identity::of(&parent, name).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => "It is not there any more.".to_owned(),
        _ => format!("It cannot be read: {error}."),
    })?;
    // The list is from the start of the run. The numbers of the mounts are from this moment, and the
    // fingerprint looks at them for everything inside.
    if mounts.any_in(path) || identity.mount != around.mount {
        return Err("Another volume is mounted in it.".to_owned());
    }
    if identity.owner != rustix::process::geteuid().as_raw() {
        return Err("It belongs to another user.".to_owned());
    }
    check_item(&parent, name, &identity)?;
    let (fingerprint, contents) =
        look_through(&parent, name, &identity, cancel).map_err(|error| {
            if cancel.is_cancelled() {
                "It was cancelled.".to_owned()
            } else {
                format!("Not everything in it can be read: {error}.")
            }
        })?;
    Ok(Held {
        parent,
        identity,
        fingerprint,
        contents,
    })
}

impl Held {
    /// Whether it is still exactly what the preview saw (S5).
    pub(crate) fn compare(&self, identity: &Identity, fingerprint: &Fingerprint) -> Checked<()> {
        changed_unless(self.identity.is_unchanged(identity) && self.fingerprint == *fingerprint)
    }

    /// The same for something in the trash. The times of the last change do not count there: removing
    /// one item changes them for another one that has the same files under other names.
    pub(crate) fn compare_in_trash(
        &self,
        identity: &Identity,
        fingerprint: &Fingerprint,
    ) -> Checked<()> {
        changed_unless(
            self.identity.is_same_object(identity)
                && self.fingerprint.lasting == fingerprint.lasting,
        )
    }
}

fn changed_unless(is_same: bool) -> Checked<()> {
    if is_same {
        Ok(())
    } else {
        Err("It has changed since the preview.".to_owned())
    }
}

/// Somebody else who can change names in the directory could swap the item during the move.
///
/// The directories further up need no such check. Whoever renames one of them changes the path to the
/// parent, not the parent itself, which is already open. The move works from there, and what it takes is
/// compared with the preview before and after.
pub(crate) fn check_parent(parent: &OwnedFd, around: &Identity) -> Checked<()> {
    if around.owner != rustix::process::geteuid().as_raw() {
        return Err("The folder around it belongs to another user.".to_owned());
    }
    match others_can_write(parent, around) {
        Ok(false) => Ok(()),
        Ok(true) => Err("Others can change the folder around it.".to_owned()),
        Err(error) => Err(format!(
            "The permissions of the folder around it cannot be read in full: {error}."
        )),
    }
}

/// Only folders and files can be items, and nobody else may be able to write to the item itself.
///
/// Folders further inside are not asked about this. What somebody changes there during the move is found
/// by the check after it, and nothing is lost by a move.
fn check_item(parent: &OwnedFd, name: &OsStr, identity: &Identity) -> Checked<()> {
    let extra = match identity.kind {
        FileType::Directory => OFlags::DIRECTORY,
        FileType::RegularFile => OFlags::empty(),
        _ => return Err("It is not a folder or a file.".to_owned()),
    };
    let unreadable = |error: io::Error| format!("It cannot be read: {error}.");
    let open = open_in(parent, name, extra).map_err(unreadable)?;
    // Opened by name, so make sure that it is the one that was looked at.
    if !Identity::of_open(&open)
        .map_err(unreadable)?
        .is_same_object(identity)
    {
        return Err("It changed while it was being looked at.".to_owned());
    }
    match others_can_write(&open, identity) {
        Ok(false) => Ok(()),
        Ok(true) => Err("Others can change it. Take away their right to write first.".to_owned()),
        Err(error) => Err(format!("Its permissions cannot be read in full: {error}.")),
    }
}

/// Whether anyone but its owner can write to something that is open.
fn others_can_write(open: impl AsFd, identity: &Identity) -> io::Result<bool> {
    let user = rustix::process::geteuid().as_raw();
    let acl = acl::read(open)?;
    Ok(allows_others(identity, acl.as_deref(), user, |group| {
        is_private_group(group, user, &read_accounts())
    }))
}

/// The same from what was read. With an access control list, the group bits of the mode are only the
/// limit for the list, so the list alone says who may write.
fn allows_others(
    identity: &Identity,
    acl: Option<&[acl::Entry]>,
    user: u32,
    is_private: impl Fn(u32) -> bool,
) -> bool {
    let Some(entries) = acl else {
        let mode = identity.mode;
        return mode & 0o002 != 0 || mode & 0o020 != 0 && !is_private(identity.group);
    };
    let limit = entries
        .iter()
        .find(|entry| entry.tag == acl::Tag::Mask)
        .map_or(0o7, |entry| entry.permissions);
    entries.iter().any(|entry| {
        let writes = entry.permissions & 0o2 != 0;
        let writes_within_limit = entry.permissions & limit & 0o2 != 0;
        match entry.tag {
            acl::Tag::Owner | acl::Tag::Mask => false,
            acl::Tag::User => writes_within_limit && entry.id != user,
            acl::Tag::OwningGroup => writes_within_limit && !is_private(identity.group),
            acl::Tag::Group => writes_within_limit && !is_private(entry.id),
            acl::Tag::Other => writes,
        }
    })
}

/// The lists of users and groups of this computer.
struct Accounts {
    users: String,
    groups: String,
}

fn read_accounts() -> Accounts {
    let read = |path| fs::read_to_string(path).unwrap_or_default();
    Accounts {
        users: read("/etc/passwd"),
        groups: read("/etc/group"),
    }
}

/// Whether a group is the own private group of a user: their primary group, with nobody else in it.
/// Ubuntu gives every user such a group, and lets it write to new folders. A user or a group that is not
/// in the lists counts as shared, as with accounts from a network.
fn is_private_group(group: u32, user: u32, accounts: &Accounts) -> bool {
    // name:password:uid:gid:…
    let mut own = None;
    for line in accounts.users.lines() {
        let fields: Vec<&str> = line.split(':').collect();
        let (Some(name), Some(uid), Some(gid)) = (fields.first(), fields.get(2), fields.get(3))
        else {
            continue;
        };
        if uid.parse() == Ok(user) {
            own.get_or_insert((*name, gid.parse() == Ok(group)));
        } else if gid.parse() == Ok(group) {
            return false;
        }
    }
    let Some((own_name, true)) = own else {
        return false;
    };
    // name:password:gid:member,member
    let mut lines = accounts
        .groups
        .lines()
        .map(|line| line.split(':').collect::<Vec<_>>())
        .filter(|fields| fields.get(2).is_some_and(|gid| gid.parse() == Ok(group)))
        .peekable();
    // Two groups can share a number, so every line with it counts.
    lines.peek().is_some()
        && lines.all(|fields| {
            let [_, _, _, members] = fields[..] else {
                return false;
            };
            members
                .split(',')
                .all(|member| member.is_empty() || member == own_name)
        })
}

#[cfg(test)]
mod tests;
