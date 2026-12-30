//! Mounted, device-backed filesystems and how full they are.

mod browse;
mod deadline;
mod key;
mod mountinfo;
mod physical;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::fs::{AtFlags, CWD, StatVfs, StatxFlags, statvfs, statx};
use serde::Serialize;
use thiserror::Error;

pub use browse::{Child, browse, check_mount};
use deadline::Measurements;
pub(crate) use key::key;
pub use key::{key as lasting_key, key_of_open as lasting_key_of_open};
pub(crate) use mountinfo::{
    DeviceNumber, Mount, parse as parse_mount_table, unescape as unescape_mount_field,
};
pub use physical::{Partition, PhysicalDisk, physical_disks};

/// The mounts visible to this process, in the format described by `proc_pid_mountinfo(5)`.
const MOUNT_TABLE: &str = "/proc/self/mountinfo";

/// Longest wait for the disks. One that stopped responding can block its system calls forever.
const TIME_LIMIT: Duration = Duration::from_secs(2);

/// Major number of loop devices, which present an image file as a disk.
const LOOP_MAJOR: u32 = 7;

/// Filesystems that can span several disks. The kernel gives them an anonymous device number, as
/// it does for pseudo filesystems, so they have to be recognised by name.
const POOLED_FILE_SYSTEMS: [&str; 3] = ["btrfs", "zfs", "bcachefs"];

/// A mounted, device-backed filesystem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    /// Kernel mount id for this reading. Never persisted or included in CLI output.
    #[serde(skip)]
    pub mount_id: u64,
    /// Where the filesystem is mounted, for display only.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub mount_point: PathBuf,
    /// The mount source, for display only: usually a path under `/dev`, a dataset name for ZFS.
    #[serde(serialize_with = "crate::lossy::serialize")]
    #[cfg_attr(feature = "typescript", ts(type = "string"))]
    pub device: OsString,
    /// Filesystem type as the kernel names it, for example `ext4`.
    pub file_system: String,
    /// Whether the filesystem is mounted read-only.
    pub read_only: bool,
    /// How full it is. `None` if that could not be read, for the reason in `problem`.
    pub capacity: Option<Capacity>,
    /// Why the capacity is unknown, for display. `None` if it is known.
    pub problem: Option<String>,
}

/// How the space of a filesystem is divided.
///
/// `total_bytes` always equals `used_bytes + reserved_bytes + available_bytes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Capacity {
    /// Size of the filesystem.
    pub total_bytes: u64,
    /// Space in use.
    pub used_bytes: u64,
    /// Space that an unprivileged user can still fill.
    pub available_bytes: u64,
    /// Free space that the filesystem holds back, such as the 5% that ext4 keeps for root by default.
    pub reserved_bytes: u64,
}

/// Why the volumes could not be listed.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum VolumeError {
    /// The kernel's mount table could not be read.
    #[error("could not read {MOUNT_TABLE}")]
    ReadMountTable(#[source] io::Error),
    /// A line of the mount table does not follow the documented format.
    #[error("line {line} of {MOUNT_TABLE} is not in the expected format: {content:?}")]
    MalformedMount {
        /// Line number, counted from 1.
        line: usize,
        /// The line itself.
        content: String,
    },
}

/// Lists the mounted, device-backed volumes, sorted by mount point.
///
/// Pseudo filesystems, squashfs, loop images, and network and FUSE mounts without a local device are
/// left out. A filesystem that is mounted in several places, for example through bind mounts, appears
/// once.
///
/// A volume whose size cannot be read, usually because it is mounted below a directory that the user
/// may not enter, is listed without a capacity. So is one that does not answer within two seconds.
///
/// # Errors
///
/// Returns an error if the kernel's mount table cannot be read or understood.
pub fn list() -> Result<Vec<Volume>, VolumeError> {
    static RUNNING: Measurements<DeviceNumber, Option<Volume>> = Measurements::new();
    let groups = group_by_file_system(mounts()?);
    Ok(measure_all(&RUNNING, groups, TIME_LIMIT, |mounts| {
        measure(mounts)
    }))
}

/// Measures all filesystems at the same time, each through its group of mounts. One that does not
/// answer in time is listed by its best mount, without a capacity.
fn measure_all(
    running: &'static Measurements<DeviceNumber, Option<Volume>>,
    groups: Vec<Vec<Mount>>,
    limit: Duration,
    measure: impl Fn(&[Mount]) -> Option<Volume> + Clone + Send + 'static,
) -> Vec<Volume> {
    let (best, measurements): (Vec<_>, Vec<_>) = groups
        .into_iter()
        .filter_map(|mounts| {
            let best = mounts.first()?.clone();
            let device_number = best.device_number;
            let measure = measure.clone();
            Some((best, (device_number, move || measure(&mounts))))
        })
        .unzip();
    let mut volumes: Vec<Volume> = running
        .run(measurements, limit)
        .into_iter()
        .zip(best)
        .filter_map(|(result, best)| match result {
            Ok(Some(volume)) => volume,
            Ok(None) => {
                let seconds = TIME_LIMIT.as_secs();
                let error = io::Error::other(format!("did not answer within {seconds} seconds"));
                Some(Volume::new(&best, Err(&error)))
            }
            Err(error) => Some(Volume::new(&best, Err(&error))),
        })
        .collect();
    volumes.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
    volumes
}

/// A place where something is mounted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountPoint {
    /// The number that the kernel gave the mount. `statx` reports the same one.
    pub id: u64,
    /// The directory. It contains no symlinks.
    pub target: PathBuf,
    /// Filesystem type as the kernel names it, for example `ext4`.
    pub file_system: String,
    /// Whether nothing can be written there.
    pub read_only: bool,
}

/// Every mount, whatever it is, in the order of the mount table. Of several at the same place, the last
/// one covers the others.
///
/// # Errors
///
/// Returns an error if the mount table cannot be read.
pub fn mount_points() -> Result<Vec<MountPoint>, VolumeError> {
    let mounts = mounts()?.into_iter();
    let points = mounts.map(|mount| MountPoint {
        id: mount.id,
        target: mount.target,
        file_system: mount.file_system,
        read_only: mount.read_only,
    });
    Ok(points.collect())
}

/// Every mount, whatever it is, in the order of the mount table.
pub(crate) fn mounts() -> Result<Vec<Mount>, VolumeError> {
    let table = std::fs::read(MOUNT_TABLE).map_err(VolumeError::ReadMountTable)?;
    mountinfo::parse(&table)
}

/// Keeps the mounts that belong to volumes and groups them by filesystem, best mount first.
fn group_by_file_system(mounts: Vec<Mount>) -> Vec<Vec<Mount>> {
    let mut groups: BTreeMap<DeviceNumber, Vec<Mount>> = BTreeMap::new();
    for mount in mounts.into_iter().filter(is_volume) {
        groups.entry(mount.device_number).or_default().push(mount);
    }
    let mut groups: Vec<Vec<Mount>> = groups.into_values().collect();
    for group in &mut groups {
        group.sort_by_key(preference);
    }
    groups
}

/// Whether the mount is a filesystem on a local device.
///
/// The kernel uses major number 0 for filesystems without a block device of their own. That covers
/// pseudo filesystems, network mounts and most of FUSE without a list of names that would go stale.
/// `fuseblk`, which `ntfs-3g` uses, sits on a block device and counts as a volume.
///
/// Images are left out because their space already counts as used on the filesystem that holds the
/// image file.
fn is_volume(mount: &Mount) -> bool {
    let is_image = mount.device_number.major == LOOP_MAJOR
        || mount.source.as_encoded_bytes().starts_with(b"/dev/loop")
        || mount.file_system == "squashfs";
    let is_on_device =
        mount.device_number.major != 0 || POOLED_FILE_SYSTEMS.contains(&mount.file_system.as_str());
    is_on_device && !is_image
}

/// Sort key that puts the most useful mount of a filesystem first: `/`, then a writable mount, then
/// the mount that exposes the largest part of the filesystem, then the shortest path.
///
/// Writable counts for more than large because image-based systems mount a whole filesystem read-only
/// at `/sysroot` and a writable part of it at `/var`. Such a disk is not read-only.
fn preference(mount: &Mount) -> (bool, bool, usize, usize) {
    (
        mount.target != Path::new("/"),
        mount.read_only,
        mount.root.len(),
        mount.target.as_os_str().len(),
    )
}

/// Measures a filesystem through the first of its mounts that can be read. If there is none, the
/// result says why the first of them could not. Returns `None` only for an empty list.
fn measure(mounts: &[Mount]) -> Option<Volume> {
    let mut first_failure = None;
    for mount in mounts {
        match read_capacity(mount) {
            Ok(capacity) => return Some(Volume::new(mount, Ok(capacity))),
            Err(error) => {
                first_failure.get_or_insert((mount, error));
            }
        }
    }
    first_failure.map(|(mount, error)| Volume::new(mount, Err(&error)))
}

fn read_capacity(mount: &Mount) -> io::Result<Capacity> {
    if is_hidden(mount) {
        return Err(io::Error::other("another mount covers this one"));
    }
    capacity_at(&mount.target)
}

/// The capacity of the filesystem that holds `path`.
pub(crate) fn capacity_at(path: &Path) -> io::Result<Capacity> {
    Capacity::from_stat(&statvfs(path)?)
}

/// Whether the mount point now leads to a different mount, whose size would be reported instead.
fn is_hidden(mount: &Mount) -> bool {
    let flags = AtFlags::NO_AUTOMOUNT | AtFlags::SYMLINK_NOFOLLOW;
    statx(CWD, &mount.target, flags, StatxFlags::MNT_ID).is_ok_and(|found| {
        // Linux before 5.8 does not report the mount id. The mount table is all there is then.
        StatxFlags::from_bits_retain(found.stx_mask).contains(StatxFlags::MNT_ID)
            && found.stx_mnt_id != mount.id
    })
}

impl Capacity {
    /// Reads the block counts from the result of `statvfs`.
    ///
    /// A filesystem of zero blocks does not exist. FUSE answers with zeros when the mount belongs to
    /// another user, so zeros mean that the size is unknown.
    fn from_stat(stat: &StatVfs) -> io::Result<Self> {
        if stat.f_blocks == 0 {
            return Err(io::Error::other("the filesystem does not report its size"));
        }
        Ok(Self::from_blocks(
            stat.f_frsize,
            stat.f_blocks,
            stat.f_bfree,
            stat.f_bavail,
        ))
    }

    /// Converts block counts to bytes so that the parts always add up to the total.
    ///
    /// Filesystems can break that rule: btrfs estimates its available blocks and may report more of
    /// them than free blocks. Such counts are clamped.
    fn from_blocks(block_size: u64, blocks: u64, free: u64, available: u64) -> Self {
        let free = free.min(blocks);
        let available = available.min(free);

        let total = blocks.saturating_mul(block_size);
        let free = free.saturating_mul(block_size);
        let available = available.saturating_mul(block_size);
        Self {
            total_bytes: total,
            used_bytes: total - free,
            available_bytes: available,
            reserved_bytes: free - available,
        }
    }
}

impl Volume {
    fn new(mount: &Mount, capacity: Result<Capacity, &io::Error>) -> Self {
        Self {
            mount_id: mount.id,
            mount_point: mount.target.clone(),
            device: mount.source.clone(),
            file_system: mount.file_system.clone(),
            read_only: mount.read_only,
            capacity: capacity.ok(),
            problem: capacity.err().map(ToString::to_string),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::ffi::OsStringExt;

    use rustix::fs::StatVfsMountFlags;

    use super::*;

    /// Mount points of the volumes in a mount table, grouped by filesystem.
    fn grouped(table: &str) -> Vec<Vec<PathBuf>> {
        group_by_file_system(mountinfo::parse(table.as_bytes()).unwrap())
            .into_iter()
            .map(|group| group.into_iter().map(|mount| mount.target).collect())
            .collect()
    }

    #[test]
    fn only_filesystems_on_local_devices_are_volumes() {
        let volumes = "\
21 1 8:2 / / rw - ext4 /dev/sda2 rw
22 21 8:1 / /boot/efi rw - vfat /dev/sda1 rw
23 21 253:0 / /encrypted rw - xfs /dev/mapper/vault rw
24 21 8:17 / /ntfs rw - fuseblk /dev/sdb1 rw
25 21 0:40 /@data /btrfs rw - btrfs /dev/sdc1 rw
26 21 0:41 / /zfs rw - zfs tank/data rw
";
        let others = "\
40 21 0:5 / /dev rw - devtmpfs udev rw
41 21 0:26 / /tmp rw - tmpfs tmpfs rw
42 21 0:4 net:[4026532281] /run/netns/a rw - nsfs nsfs rw
43 21 0:50 / /overlay rw - overlay overlay rw
44 21 0:51 / /nfs rw - nfs4 server.example:/export rw
45 21 0:52 / /smb rw - cifs //server.example/share rw
46 21 0:53 / /sshfs rw - fuse.sshfs user@server.example: rw
47 21 0:54 / /fuse rw - fuse /dev/fuse rw
48 21 7:0 / /package ro - squashfs /dev/loop0 ro
49 21 8:33 / /live ro - squashfs /dev/sdc1 ro
50 21 7:1 / /iso ro - iso9660 /dev/loop1 ro
51 21 0:55 / /image rw - btrfs /dev/loop2 rw
";
        let mut found: Vec<PathBuf> = grouped(&format!("{volumes}{others}")).concat();
        found.sort();
        let expected = ["/", "/boot/efi", "/btrfs", "/encrypted", "/ntfs", "/zfs"];
        assert_eq!(found, expected.map(PathBuf::from));
    }

    #[test]
    fn bind_mounts_and_repeated_mounts_are_one_filesystem() {
        // /p exposes only a part of the filesystem, so its shorter path does not make it better.
        let table = "\
30 21 8:17 /projects /p rw - ext4 /dev/sdb1 rw
31 21 8:17 / /srv/data rw - ext4 /dev/sdb1 rw
32 21 8:17 / /data rw - ext4 /dev/sdb1 rw
";
        assert_eq!(
            grouped(table),
            [["/data", "/srv/data", "/p"].map(PathBuf::from)],
        );
    }

    #[test]
    fn the_root_mount_represents_its_filesystem() {
        let table = "\
21 1 0:40 /@ / rw - btrfs /dev/sda2 rw
22 21 0:40 /@home /home rw - btrfs /dev/sda2 rw
23 21 0:40 / /mnt/pool rw - btrfs /dev/sda2 rw
";
        assert_eq!(
            grouped(table),
            [["/", "/mnt/pool", "/home"].map(PathBuf::from)],
        );
    }

    #[test]
    fn a_writable_mount_represents_a_filesystem_that_is_also_mounted_read_only() {
        let table = "\
30 21 8:3 / /sysroot ro - ext4 /dev/sda3 rw
31 21 8:3 /deploy/etc /etc rw - ext4 /dev/sda3 rw
32 21 8:3 /var /var rw - ext4 /dev/sda3 rw
";
        assert_eq!(
            grouped(table),
            [["/var", "/etc", "/sysroot"].map(PathBuf::from)],
        );
    }

    fn stat(blocks: u64, free: u64, available: u64) -> StatVfs {
        StatVfs {
            // The preferred size for I/O. The counts below are in units of `f_frsize`.
            f_bsize: 1 << 20,
            f_frsize: 4096,
            f_blocks: blocks,
            f_bfree: free,
            f_bavail: available,
            f_files: 0,
            f_ffree: 0,
            f_favail: 0,
            f_fsid: 0,
            f_flag: StatVfsMountFlags::empty(),
            f_namemax: 255,
        }
    }

    #[test]
    fn capacity_separates_reserved_space() {
        // 100 blocks of 4 KiB, 40 of them free, 5 of those kept for root.
        let capacity = Capacity::from_stat(&stat(100, 40, 35)).unwrap();
        let expected = Capacity {
            total_bytes: 100 * 4096,
            used_bytes: 60 * 4096,
            available_bytes: 35 * 4096,
            reserved_bytes: 5 * 4096,
        };
        assert_eq!(capacity, expected);
    }

    #[test]
    fn a_size_of_zero_is_unknown() {
        assert!(Capacity::from_stat(&stat(0, 0, 0)).is_err());
    }

    const CAPACITY: Capacity = Capacity {
        total_bytes: 100,
        used_bytes: 60,
        available_bytes: 35,
        reserved_bytes: 5,
    };

    #[test]
    fn a_volume_combines_its_mount_and_its_capacity() {
        let mount = &mountinfo::parse(b"36 35 8:1 / /data ro - ext4 /dev/sda1 rw").unwrap()[0];
        let expected = Volume {
            mount_id: 36,
            mount_point: "/data".into(),
            device: "/dev/sda1".into(),
            file_system: "ext4".into(),
            read_only: true,
            capacity: Some(CAPACITY),
            problem: None,
        };
        assert_eq!(Volume::new(mount, Ok(CAPACITY)), expected);
    }

    #[test]
    fn capacity_always_adds_up() {
        let counts = [0, 1, 4095, 1 << 40, u64::MAX / 4096, u64::MAX];
        for block_size in [0, 1, 512, 4096, 1 << 20] {
            for blocks in counts {
                for free in counts {
                    for available in counts {
                        let parts = Capacity::from_blocks(block_size, blocks, free, available);
                        assert_eq!(
                            parts.total_bytes,
                            parts.used_bytes + parts.reserved_bytes + parts.available_bytes,
                            "{block_size} {blocks} {free} {available}",
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn serializes_to_the_documented_json() {
        let known = Volume {
            mount_id: 36,
            mount_point: OsString::from_vec(b"/media/caf\xe9".to_vec()).into(),
            device: "/dev/sda1".into(),
            file_system: "ext4".into(),
            read_only: false,
            capacity: Some(CAPACITY),
            problem: None,
        };
        let unknown = Volume {
            capacity: None,
            problem: Some("permission denied".into()),
            ..known.clone()
        };
        let expected = serde_json::json!([
            {
                "mountPoint": "/media/caf\u{fffd}",
                "device": "/dev/sda1",
                "fileSystem": "ext4",
                "readOnly": false,
                "capacity": {
                    "totalBytes": 100,
                    "usedBytes": 60,
                    "availableBytes": 35,
                    "reservedBytes": 5,
                },
                "problem": null,
            },
            {
                "mountPoint": "/media/caf\u{fffd}",
                "device": "/dev/sda1",
                "fileSystem": "ext4",
                "readOnly": false,
                "capacity": null,
                "problem": "permission denied",
            },
        ]);
        assert_eq!(serde_json::to_value([known, unknown]).unwrap(), expected);
    }

    #[test]
    fn a_covered_mount_is_recognised_by_its_mount_id() {
        let table = std::fs::read(MOUNT_TABLE).unwrap();
        let mut root = mountinfo::parse(&table)
            .unwrap()
            .into_iter()
            .rfind(|mount| mount.target == Path::new("/"))
            .unwrap();
        assert!(!is_hidden(&root));

        // The path now leads to a mount with another id, as it does when one mount covers another.
        root.id += 1;
        assert!(is_hidden(&root));
        assert!(read_capacity(&root).is_err());
    }

    #[test]
    fn measures_through_another_mount_when_the_first_cannot_be_read() {
        let mount = |id: u64, target: &str| Mount {
            id,
            device_number: DeviceNumber { major: 8, minor: 1 },
            root: "/".into(),
            target: target.into(),
            read_only: false,
            file_system: "ext4".into(),
            source: "/dev/sda1".into(),
            super_options: "rw".into(),
        };
        let table = std::fs::read(MOUNT_TABLE).unwrap();
        let root_id = mountinfo::parse(&table)
            .unwrap()
            .into_iter()
            .rfind(|mount| mount.target == Path::new("/"))
            .unwrap()
            .id;
        let missing = mount(1, "/no/such/directory");

        let volume = measure(&[missing.clone(), mount(root_id, "/")]).unwrap();
        assert_eq!(volume.mount_point, Path::new("/"));
        assert!(volume.capacity.is_some());

        let unknown = measure(&[missing]).unwrap();
        assert_eq!(unknown.mount_point, Path::new("/no/such/directory"));
        assert_eq!(unknown.capacity, None);
        assert!(unknown.problem.is_some());
    }

    #[test]
    fn a_filesystem_that_does_not_answer_is_listed_without_a_capacity() {
        static RUNNING: Measurements<DeviceNumber, Option<Volume>> = Measurements::new();
        let table = "\
21 1 8:2 / /z rw - ext4 /dev/sda2 rw
22 21 8:1 / /stuck rw - ext4 /dev/sda1 rw
23 21 8:1 /part /a rw - ext4 /dev/sda1 rw
24 21 8:3 / /b rw - ext4 /dev/sda3 rw
";
        let groups = group_by_file_system(mountinfo::parse(table.as_bytes()).unwrap());
        let (release, released) = std::sync::mpsc::channel::<()>();
        let released = std::sync::Arc::new(std::sync::Mutex::new(released));
        // Long enough for the two that answer, however busy the computer is.
        let limit = Duration::from_millis(500);
        let volumes = measure_all(&RUNNING, groups, limit, move |mounts| {
            if mounts[0].device_number.minor == 1 {
                released.lock().unwrap().recv().ok();
            }
            Some(Volume::new(&mounts[0], Ok(CAPACITY)))
        });
        drop(release);

        let found: Vec<_> = volumes
            .iter()
            .map(|volume| {
                let mount_point = volume.mount_point.to_str().unwrap();
                (mount_point, volume.capacity, volume.problem.as_deref())
            })
            .collect();
        let problem = Some("did not answer within 2 seconds");
        assert_eq!(
            found,
            [
                ("/b", Some(CAPACITY), None),
                ("/stuck", None, problem),
                ("/z", Some(CAPACITY), None),
            ],
        );
    }

    #[test]
    fn lists_the_volumes_of_this_machine() {
        let volumes = list().unwrap();
        assert!(volumes.is_sorted_by(|a, b| a.mount_point < b.mount_point));
        for volume in volumes {
            assert_ne!(
                volume.capacity.is_some(),
                volume.problem.is_some(),
                "{volume:?}",
            );
        }
    }
}
