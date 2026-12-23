//! Lets only one cleanup run at a time, also across processes.

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::os::fd::OwnedFd;
use std::path::Path;

use reclaimfs_core::store::Store;
use rustix::fs::FlockOperation;

use crate::handles::Mounts;
use crate::{CleanupError, act};

/// Filesystems that other machines can use at the same time. A lock there may hold on this machine only.
/// `fuse` and `fuse.*` belong here too, because `sshfs` is one of them.
const SHARED: [&str; 9] = [
    "nfs", "nfs4", "cifs", "smb3", "ceph", "9p", "afs", "lustre", "fuse",
];

/// Held while a cleanup runs. The system lets go of it when the process ends, however that happens, so
/// the file stays and no lock is ever left over.
#[derive(Debug)]
pub(crate) struct Lock(OwnedFd);

impl Drop for Lock {
    /// Closing is not enough: a program that is being started at this moment holds a copy of the file for
    /// an instant, and the lock would stay with it.
    fn drop(&mut self) {
        let _ = rustix::fs::flock(&self.0, FlockOperation::Unlock);
    }
}

/// Takes the lock next to the database, or says that somebody else has it.
pub(crate) fn take(database: &Path) -> Result<Lock, CleanupError> {
    // Creates the folder of the database if it is not there yet, as every use of it does.
    drop(Store::open(database)?);
    let mounts = Mounts::read()?;
    let open = || -> io::Result<OwnedFd> {
        let directory = database.parent().ok_or(io::ErrorKind::NotFound)?;
        let real = fs::canonicalize(directory)?;
        let mount = mounts
            .of(&real)
            .ok_or_else(|| io::Error::other("the journal is on no known volume"))?;
        if is_shared(&mount.file_system) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the journal is on a network filesystem, where a lock cannot be relied on",
            ));
        }
        act::open_lock_file(File::open(real)?, OsStr::new("cleanup.lock"))
    };
    let file = open().map_err(CleanupError::Lock)?;
    match rustix::fs::flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Lock(file)),
        Err(rustix::io::Errno::WOULDBLOCK) => Err(CleanupError::Busy),
        // Also a filesystem that has no locks at all.
        Err(error) => Err(CleanupError::Lock(error.into())),
    }
}

fn is_shared(file_system: &str) -> bool {
    SHARED.contains(&file_system) || file_system.starts_with("fuse.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filesystem_that_other_machines_share_is_refused() {
        for name in ["nfs", "nfs4", "cifs", "9p", "fuse", "fuse.sshfs"] {
            assert!(is_shared(name), "{name}");
        }
        for name in ["ext4", "btrfs", "xfs", "zfs", "tmpfs", "overlay", "fuseblk"] {
            assert!(!is_shared(name), "{name}");
        }
    }
}
