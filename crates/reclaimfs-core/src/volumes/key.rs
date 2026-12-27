//! A name for a filesystem that is still the same after a restart.

use std::fs;
use std::os::fd::AsFd;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::Path;

/// Where udev links the block devices by the UUIDs of their filesystems.
const BY_UUID: &str = "/dev/disk/by-uuid";

/// Filesystems that keep the number of a file on the disk, so it is the same after a restart or after
/// the drive was plugged in again. Nothing gets on this list without knowing that.
///
/// - ext2 to ext4, XFS, F2FS, JFS and NILFS2 find a file on the disk by its inode number.
/// - Btrfs, bcachefs and ZFS store the number with the file in their trees.
/// - NTFS: the number is that of the file's record on the disk, in `ntfs3`
///   (`fs/ntfs3/inode.c`, `ntfs_set_inode`) and in NTFS-3G (`st_ino = ni->mft_no`).
///
/// FAT and exFAT have no such numbers. Linux makes them up while the volume is mounted:
/// `inode->i_ino = iunique(...)` in `fs/fat/inode.c` and `fs/exfat/inode.c`. For the network,
/// memory and most of FUSE nothing is known, and `overlay` takes them from what lies under it.
const LASTING: [&str; 12] = [
    "ext2", "ext3", "ext4", "xfs", "btrfs", "zfs", "bcachefs", "f2fs", "jfs", "nilfs2", "ntfs",
    "ntfs3",
];

/// What the mount table calls a FUSE filesystem on a block device. NTFS-3G is one, and so is the FUSE
/// driver of exFAT, which numbers files as it likes.
const FUSE_ON_A_DISK: &str = "fuseblk";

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
    let device = fs::metadata(&path).ok()?.dev();
    identify(&file_system, by_uuid, device, || {
        fsid(rustix::fs::statvfs(&path).ok()?.f_fsid)
    })
}

/// The same key as [`key`] for an open directory, even if its path has since changed.
/// Pass the filesystem type of the mount identified by the handle's mount ID.
#[must_use]
pub fn key_of_open(directory: impl AsFd, file_system: &str) -> Option<String> {
    let device = rustix::fs::fstat(&directory).ok()?.st_dev;
    identify(file_system, Path::new(BY_UUID), device, || {
        fsid(rustix::fs::fstatvfs(directory).ok()?.f_fsid)
    })
}

fn identify(
    file_system: &str,
    by_uuid: &Path,
    device: u64,
    fallback: impl FnOnce() -> Option<String>,
) -> Option<String> {
    if file_system == FUSE_ON_A_DISK {
        return uuid(by_uuid, device)
            .filter(|uuid| is_of_ntfs(uuid))
            .map(|uuid| format!("uuid:{uuid}"));
    }
    if !is_lasting(file_system) {
        return None;
    }
    uuid(by_uuid, device)
        .map(|uuid| format!("uuid:{uuid}"))
        .or_else(fallback)
}

fn is_lasting(file_system: &str) -> bool {
    LASTING.contains(&file_system)
}

/// The UUID of NTFS has 16 hexadecimal digits. That of FAT and exFAT is like `1A2B-3C4D`.
fn is_of_ntfs(uuid: &str) -> bool {
    uuid.len() == 16 && uuid.bytes().all(|byte| byte.is_ascii_hexdigit())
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
        for name in ["ext4", "xfs", "btrfs", "zfs", "bcachefs", "f2fs", "ntfs3"] {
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
            "fuseblk",
            "something-new",
        ] {
            assert!(!is_lasting(name), "{name}");
        }
    }

    #[test]
    fn fat_forgets_its_numbers() {
        for name in ["vfat", "msdos", "exfat"] {
            assert!(!is_lasting(name), "{name}");
        }
    }

    #[test]
    fn behind_fuse_only_ntfs_keeps_its_numbers() {
        assert!(is_of_ntfs("01D2A3B4C5D6E7F8"));
        for uuid in ["1A2B-3C4D", "", "01D2A3B4C5D6E7F", "01D2A3B4-C5D6E7F8"] {
            assert!(!is_of_ntfs(uuid), "{uuid}");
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
