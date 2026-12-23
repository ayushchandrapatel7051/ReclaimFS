//! A name for a filesystem that is still the same after a restart.

use std::fs;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;

/// Where udev links the block devices by the UUIDs of their filesystems.
const BY_UUID: &str = "/dev/disk/by-uuid";

/// Filesystems whose inode numbers or ids are new after a restart, or are given out by another
/// machine. `fuse` and `fuse.*` belong here too: what is behind them is unknown, and `sshfs` is one of
/// them. `fuseblk`, which is on a local disk, does not.
const NOT_LASTING: [&str; 14] = [
    "tmpfs", "ramfs", "devtmpfs", "overlay", "nfs", "nfs4", "cifs", "smb3", "ceph", "9p", "afs",
    "virtiofs", "lustre", "fuse",
];

/// The key of the filesystem that holds `path`, for what is remembered of its files by their inode
/// numbers. `None` if the filesystem has nothing that tells it from others after a restart.
#[must_use]
pub fn key(path: &Path) -> Option<String> {
    key_in(path, Path::new(BY_UUID))
}

/// The same with another directory of links.
fn key_in(path: &Path, by_uuid: &Path) -> Option<String> {
    let path = fs::canonicalize(path).ok()?;
    // Of several mounts at the same place, the last one covers the others.
    let file_system = super::mounts()
        .ok()?
        .into_iter()
        .filter(|mount| path.starts_with(&mount.target))
        .max_by_key(|mount| mount.target.as_os_str().len())?
        .file_system;
    if !is_lasting(&file_system) {
        return None;
    }
    uuid(by_uuid, fs::metadata(&path).ok()?.dev())
        .map(|uuid| format!("uuid:{uuid}"))
        .or_else(|| fsid(rustix::fs::statvfs(&path).ok()?.f_fsid))
}

fn is_lasting(file_system: &str) -> bool {
    !NOT_LASTING.contains(&file_system) && !file_system.starts_with("fuse.")
}

/// The name in `by_uuid` of the block device with this number. Btrfs gives its files a device number
/// that no block device has.
fn uuid(by_uuid: &Path, device: u64) -> Option<String> {
    fs::read_dir(by_uuid)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            fs::metadata(entry.path()).is_ok_and(|target| {
                target.file_type().is_block_device() && target.rdev() == device
            })
        })
        .filter_map(|entry| entry.file_name().into_string().ok())
        // There is one. Should there ever be more, the answer must not depend on their order.
        .min()
}

fn fsid(id: u64) -> Option<String> {
    (id != 0).then(|| format!("fsid:{id:016x}"))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// A directory of its own for one test, removed when the test ends.
    struct Directory(PathBuf);

    impl Directory {
        fn new(parent: &Path) -> Self {
            static COUNT: AtomicU32 = AtomicU32::new(0);
            let number = COUNT.fetch_add(1, Ordering::Relaxed);
            let name = format!("reclaimfs-key-{}-{number}", std::process::id());
            let path = parent.join(name);
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Directory {
        #[expect(
            clippy::disallowed_methods,
            reason = "removes the directory of this test"
        )]
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn filesystems_that_forget_their_numbers_have_no_key() {
        for name in ["ext4", "xfs", "btrfs", "zfs", "bcachefs", "vfat", "fuseblk"] {
            assert!(is_lasting(name), "{name}");
        }
        for name in [
            "tmpfs",
            "ramfs",
            "overlay",
            "nfs",
            "nfs4",
            "cifs",
            "9p",
            "virtiofs",
            "fuse",
            "fuse.sshfs",
        ] {
            assert!(!is_lasting(name), "{name}");
        }
    }

    #[test]
    fn an_id_of_zero_is_no_id() {
        assert_eq!(fsid(0), None);
        assert_eq!(fsid(0x2a).as_deref(), Some("fsid:000000000000002a"));
    }

    #[test]
    fn the_uuid_is_the_name_of_the_link_to_the_device() {
        let directory = Directory::new(&std::env::temp_dir());
        // Any block device will do: only its number is looked at, which needs no rights.
        let Some(device) = fs::read_dir("/dev")
            .unwrap()
            .filter_map(Result::ok)
            .find(|entry| entry.file_type().is_ok_and(|kind| kind.is_block_device()))
        else {
            return;
        };
        let number = fs::metadata(device.path()).unwrap().rdev();
        let plain = directory.0.join("plain-file");
        fs::File::create_new(&plain).unwrap();
        symlink(&plain, directory.0.join("0000-file")).unwrap();
        symlink("/dev/null", directory.0.join("0001-not-a-block-device")).unwrap();
        symlink(directory.0.join("gone"), directory.0.join("0002-gone")).unwrap();
        assert_eq!(uuid(&directory.0, number), None);

        // udev writes a space in a name like this.
        symlink(device.path(), directory.0.join(r"My\x20Disk")).unwrap();
        assert_eq!(uuid(&directory.0, number).as_deref(), Some(r"My\x20Disk"));
        assert_eq!(uuid(&directory.0, number + 1_000_000), None);
        assert_eq!(uuid(&directory.0.join("gone"), number), None);
    }

    #[test]
    fn without_a_link_the_id_of_the_filesystem_is_the_key() {
        let empty = Directory::new(&std::env::temp_dir());
        // The source tree, which is on a disk wherever the tests usually run.
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let found = key_in(here, &empty.0);
        assert!(
            found
                .iter()
                .all(|key| key.starts_with("fsid:") && key.len() == 21),
            "{found:?}"
        );
        assert_eq!(found, key_in(&here.join("src"), &empty.0));
        assert_eq!(key_in(&here.join("gone"), &empty.0), None);
    }

    #[test]
    fn a_folder_in_memory_has_no_key() {
        let shared = Path::new("/dev/shm");
        let is_in_memory = super::super::mounts()
            .unwrap()
            .iter()
            .any(|mount| mount.target == shared && mount.file_system == "tmpfs");
        if is_in_memory {
            assert_eq!(key(shared), None);
        }
    }
}
