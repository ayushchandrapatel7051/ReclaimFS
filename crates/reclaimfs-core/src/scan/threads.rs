//! How many threads list directories.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::thread;

use rustix::fs::{major, minor};

use crate::volumes::DeviceNumber;

const ON_SSD: usize = 8;

/// More threads make the heads of a rotating disk jump between more places.
const ON_ROTATING_DISK: usize = 2;

/// The number of threads for a directory on `device`, which was mounted from `source`.
pub(super) fn choose(device: u64, source: Option<&OsStr>) -> usize {
    let device = DeviceNumber {
        major: major(device),
        minor: minor(device),
    };
    let disk = disk(device, || source.and_then(block_device));
    let rotational = disk.and_then(|disk| is_rotational(disk, |path| fs::read(path).ok()));
    let available = thread::available_parallelism().map_or(1, usize::from);
    count(rotational, available)
}

fn count(rotational: Option<bool>, available: usize) -> usize {
    let wanted = if rotational == Some(true) {
        ON_ROTATING_DISK
    } else {
        ON_SSD
    };
    wanted.min(available)
}

/// The block device that holds a filesystem. Filesystems with the major number 0, such as Btrfs,
/// have no device number of their own that leads there, so the mount source has to.
fn disk(
    device: DeviceNumber,
    source: impl FnOnce() -> Option<DeviceNumber>,
) -> Option<DeviceNumber> {
    if device.major == 0 {
        source()
    } else {
        Some(device)
    }
}

/// The device number of a block device under `/dev`.
fn block_device(source: &OsStr) -> Option<DeviceNumber> {
    if !source.as_bytes().starts_with(b"/dev/") {
        return None;
    }
    let metadata = fs::metadata(source).ok()?;
    metadata
        .file_type()
        .is_block_device()
        .then(|| DeviceNumber {
            major: major(metadata.rdev()),
            minor: minor(metadata.rdev()),
        })
}

/// Reads `queue/rotational` in sysfs through `read`. A partition has no `queue` directory of its own,
/// the disk above it has.
fn is_rotational(device: DeviceNumber, read: impl Fn(&Path) -> Option<Vec<u8>>) -> Option<bool> {
    let directory = PathBuf::from(format!("/sys/dev/block/{}:{}", device.major, device.minor));
    let value = read(&directory.join("queue/rotational"))
        .or_else(|| read(&directory.join("../queue/rotational")))?;
    match value.trim_ascii() {
        b"0" => Some(false),
        b"1" => Some(true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICE: DeviceNumber = DeviceNumber { major: 8, minor: 1 };

    #[test]
    fn rotating_disks_get_fewer_threads_and_no_disk_gets_more_than_the_processor_has() {
        assert_eq!(count(Some(false), 16), 8);
        assert_eq!(count(None, 16), 8);
        assert_eq!(count(Some(true), 16), 2);
        assert_eq!(count(Some(false), 4), 4);
        assert_eq!(count(Some(true), 1), 1);
    }

    #[test]
    fn only_a_filesystem_without_a_device_number_asks_its_mount_source() {
        let anonymous = DeviceNumber {
            major: 0,
            minor: 40,
        };
        assert_eq!(disk(anonymous, || Some(DEVICE)), Some(DEVICE));
        assert_eq!(disk(anonymous, || None), None);
        assert_eq!(disk(DEVICE, || None), Some(DEVICE));
        assert_eq!(block_device(OsStr::new("tmpfs")), None);
        assert_eq!(block_device(OsStr::new("/dev/null")), None);
    }

    #[test]
    fn a_partition_is_judged_by_its_disk() {
        let on = |found: &'static str, value: &'static [u8]| {
            is_rotational(DEVICE, |path| {
                (path == Path::new(found)).then(|| value.to_vec())
            })
        };
        let own = "/sys/dev/block/8:1/queue/rotational";
        let above = "/sys/dev/block/8:1/../queue/rotational";
        assert_eq!(on(own, b"0\n"), Some(false));
        assert_eq!(on(above, b"1\n"), Some(true));
        assert_eq!(on(above, b"?\n"), None);
        assert_eq!(on("/nowhere", b"1\n"), None);
    }
}
