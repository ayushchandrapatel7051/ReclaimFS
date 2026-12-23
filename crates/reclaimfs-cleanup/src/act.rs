//! Every call of this program that changes a file of the user or the trash. There is none anywhere else.
//!
//! All of them work on a name in a directory that is already open, never on a whole path, so nothing that
//! happens to the directories above can lead them somewhere else. None of them follows a symlink, and
//! none replaces something that is there.

#![expect(
    clippy::disallowed_methods,
    reason = "S1: the one place that may change files, see docs/SAFETY.md"
)]

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd, OwnedFd};

use rustix::fs::{AtFlags, Mode, OFlags, RenameFlags};

/// Moves an entry to another directory of the same mount. Fails if the new name is taken.
pub(crate) fn rename(
    from: impl AsFd,
    name: &OsStr,
    to: impl AsFd,
    new_name: &OsStr,
) -> io::Result<()> {
    rustix::fs::renameat_with(from, name, to, new_name, RenameFlags::NOREPLACE)?;
    Ok(())
}

/// Creates a file that only the user can read, writes it to the disk and closes it. Fails if the name is
/// taken. If it cannot be written, as on a full disk, it is removed again.
pub(crate) fn create_file(directory: impl AsFd, name: &OsStr, contents: &[u8]) -> io::Result<()> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let file = rustix::fs::openat(&directory, name, flags, Mode::from_raw_mode(0o600))?;
    let mut file = File::from(file);
    let written = file.write_all(contents).and_then(|()| file.sync_all());
    if written.is_err() {
        // A half written file, as on a full disk, would stay in the way for good. The call above
        // created it, so it is nobody else's.
        let _ = remove_file(&directory, name);
    }
    written
}

/// Creates a directory that only the user can use. Fails if the name is taken.
pub(crate) fn create_directory(directory: impl AsFd, name: &OsStr) -> io::Result<()> {
    rustix::fs::mkdirat(directory, name, Mode::from_raw_mode(0o700))?;
    Ok(())
}

/// Removes a name that is no directory.
pub(crate) fn remove_file(directory: impl AsFd, name: &OsStr) -> io::Result<()> {
    rustix::fs::unlinkat(directory, name, AtFlags::empty())?;
    Ok(())
}

/// Removes an empty directory.
pub(crate) fn remove_directory(directory: impl AsFd, name: &OsStr) -> io::Result<()> {
    rustix::fs::unlinkat(directory, name, AtFlags::REMOVEDIR)?;
    Ok(())
}

/// Lets the user change what is in a directory. Only for directories in the trash that are removed next.
pub(crate) fn make_writable(directory: impl AsFd) -> io::Result<()> {
    rustix::fs::fchmod(directory, Mode::from_raw_mode(0o700))?;
    Ok(())
}

/// Opens the file whose lock keeps two cleanups apart, and creates it if needed. It stays empty.
pub(crate) fn open_lock_file(directory: impl AsFd, name: &OsStr) -> io::Result<OwnedFd> {
    let flags = OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok(rustix::fs::openat(
        directory,
        name,
        flags,
        Mode::from_raw_mode(0o600),
    )?)
}

/// Waits until the names in a directory are on the disk, so that a power failure cannot take them back.
pub(crate) fn sync(directory: impl AsFd) -> io::Result<()> {
    rustix::fs::fsync(directory)?;
    Ok(())
}
