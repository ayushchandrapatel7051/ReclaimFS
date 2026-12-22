//! What the filesystem says about one entry.

use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::OnceLock;

use crate::tree::Kind;

/// `st_blocks` counts in this unit on Linux, whatever the block size of the filesystem is.
const STAT_BLOCK: u64 = 512;

/// The result of one `lstat` call, reduced to what a scan needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// What the entry is.
    pub kind: Kind,
    /// Disk space in use.
    pub allocated_bytes: u64,
    /// Length of a regular file or symlink. Zero for everything else, as in GNU `du --apparent-size`.
    pub apparent_bytes: u64,
    /// Last change of the content, in Unix seconds.
    pub modified: i64,
    /// Device number of the filesystem.
    pub device: u64,
    /// Inode number, unique within the device.
    pub inode: u64,
    /// Number of hard links.
    pub links: u64,
    /// Whether it belongs to the user who runs this process.
    pub owned: bool,
}

/// The user who runs this process. It never changes, and asking for every file would take longer than
/// everything else that is done with one.
fn current_user() -> u32 {
    static USER: OnceLock<u32> = OnceLock::new();
    *USER.get_or_init(|| rustix::process::geteuid().as_raw())
}

impl Entry {
    /// Reads an entry without following a symlink.
    ///
    /// # Errors
    ///
    /// Returns the error of the system call.
    pub fn read(path: &Path) -> io::Result<Self> {
        fs::symlink_metadata(path).map(|metadata| Self::from(&metadata))
    }
}

/// The metadata must come from `lstat`, as `symlink_metadata` and `DirEntry::metadata` return it.
impl From<&Metadata> for Entry {
    fn from(metadata: &Metadata) -> Self {
        let file_type = metadata.file_type();
        let kind = if file_type.is_dir() {
            Kind::Directory
        } else if file_type.is_file() {
            Kind::File
        } else if file_type.is_symlink() {
            Kind::Symlink
        } else {
            Kind::Other
        };
        Self {
            kind,
            allocated_bytes: metadata.blocks().saturating_mul(STAT_BLOCK),
            apparent_bytes: match kind {
                Kind::File | Kind::Symlink => metadata.len(),
                Kind::Directory | Kind::Other => 0,
            },
            modified: metadata.mtime(),
            device: metadata.dev(),
            inode: metadata.ino(),
            links: metadata.nlink(),
            owned: metadata.uid() == current_user(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Write;
    use std::os::unix::fs::{FileExt, symlink};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::time::UNIX_EPOCH;

    use super::*;

    /// A directory of its own for one test, removed when the test ends.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(test: &str) -> Self {
            let name = format!("reclaimfs-entry-{}-{test}", std::process::id());
            let path = std::env::temp_dir().join(name);
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn file(&self, name: &str, content: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            let mut file = File::create_new(&path).unwrap();
            file.write_all(content).unwrap();
            // Block counts can change until the filesystem has written the file.
            file.sync_all().unwrap();
            path
        }
    }

    impl Drop for TempDir {
        #[expect(
            clippy::disallowed_methods,
            reason = "removes the fixtures that this test created"
        )]
        fn drop(&mut self) {
            // Leftovers in the temporary directory are no reason to fail.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reads_a_file_and_a_directory() {
        let temp = TempDir::new("file");
        let path = temp.file("data", &[1; 5000]);
        let metadata = fs::metadata(&path).unwrap();

        let file = Entry::read(&path).unwrap();
        assert_eq!(file.kind, Kind::File);
        assert_eq!(file.apparent_bytes, 5000);
        assert!(file.allocated_bytes >= 5000);
        assert_eq!(file.allocated_bytes, metadata.blocks() * 512);
        assert_eq!(file.links, 1);
        assert_eq!((file.device, file.inode), (metadata.dev(), metadata.ino()));
        let modified = metadata.modified().unwrap();
        let seconds = modified.duration_since(UNIX_EPOCH).unwrap().as_secs();
        assert_eq!(u64::try_from(file.modified).unwrap(), seconds);

        let directory = Entry::read(&temp.0).unwrap();
        assert_eq!(directory.kind, Kind::Directory);
        // The filesystem reports a length for a directory, which `du` does not count.
        assert_eq!(directory.apparent_bytes, 0);
    }

    #[test]
    fn does_not_follow_a_symlink() {
        let temp = TempDir::new("symlink");
        temp.file("target", &[1; 5000]);
        let path = temp.0.join("link");
        symlink("target", &path).unwrap();

        let link = Entry::read(&path).unwrap();
        assert_eq!(link.kind, Kind::Symlink);
        assert_eq!(link.apparent_bytes, "target".len() as u64);
    }

    #[test]
    fn a_sparse_file_is_longer_than_its_space() {
        let temp = TempDir::new("sparse");
        let path = temp.0.join("sparse");
        let file = File::create_new(&path).unwrap();
        file.write_all_at(b"x", 1 << 30).unwrap();
        file.sync_all().unwrap();

        let entry = Entry::read(&path).unwrap();
        assert_eq!(entry.apparent_bytes, (1 << 30) + 1);
        assert!(entry.allocated_bytes < 1 << 20);
    }

    #[test]
    fn a_socket_has_no_length() {
        let temp = TempDir::new("socket");
        let path = temp.0.join("socket");
        let _listener = UnixListener::bind(&path).unwrap();

        let socket = Entry::read(&path).unwrap();
        assert_eq!(socket.kind, Kind::Other);
        assert_eq!(socket.apparent_bytes, 0);
    }

    #[test]
    fn hard_links_share_an_inode() {
        let temp = TempDir::new("links");
        let first = temp.file("first", b"data");
        let second = temp.0.join("second");
        fs::hard_link(&first, &second).unwrap();

        let first = Entry::read(&first).unwrap();
        assert_eq!(first, Entry::read(&second).unwrap());
        assert_eq!(first.links, 2);
    }

    #[test]
    fn a_missing_entry_is_an_error() {
        let temp = TempDir::new("missing");
        let error = Entry::read(&temp.0.join("missing")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
