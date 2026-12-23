//! Opens files only to read them.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use rustix::fs::OFlags;

/// Opens a regular file to read it. Its access time stays as it is, where Linux allows that: for files
/// of the user. A symlink is not followed.
pub(crate) fn open(path: &Path) -> io::Result<File> {
    let open = |flags: OFlags| {
        // Should a pipe have taken the place of the file, opening it must not wait for a writer.
        let flags = flags | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        OpenOptions::new()
            .read(true)
            .custom_flags(flags.bits().cast_signed())
            .open(path)
    };
    let file = open(OFlags::NOATIME).or_else(|_| open(OFlags::empty()))?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    Ok(file)
}
