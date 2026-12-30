//! Identify sibling partitions from the kernel's block device hierarchy.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::{DeviceNumber, Mount, Volume, VolumeError, is_volume, mounts};

/// Mounted partitions that share one verified parent disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhysicalDisk {
    /// The kernel name of the physical disk, for display only.
    pub name: String,
    /// One selected mount per filesystem, ordered by path.
    pub partitions: Vec<Partition>,
}

/// One mounted partition in a disk scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partition {
    /// Kernel id of the mount at the time of listing.
    pub mount_id: u64,
    /// The volume list may represent this device by a writable subfolder.
    pub volume_id: u64,
    /// Original bytes of the mount point.
    pub path: PathBuf,
}

/// Group the volumes chosen by [`super::list`] when at least two are direct partitions
/// of one disk. A standalone filesystem already has a single-volume scan.
///
/// # Errors
/// Returns an error if the mount table cannot be read.
pub fn physical_disks(volumes: &[Volume]) -> Result<Vec<PhysicalDisk>, VolumeError> {
    let table = mounts()?;
    let selected = volumes
        .iter()
        .map(|v| (v.mount_id, v.mount_point.as_path()))
        .collect();
    Ok(group(&table, &selected, parent_disk))
}

fn parent_disk(device: DeviceNumber) -> Option<PathBuf> {
    let link = format!("/sys/dev/block/{}:{}", device.major, device.minor);
    let path = fs::canonicalize(link).ok()?;
    // Device mapper, loop and RAID devices can represent several disks, or only an image.
    if !path.starts_with("/sys/devices")
        || path.starts_with("/sys/devices/virtual")
        || !path.join("partition").is_file()
    {
        return None;
    }
    Some(path.parent()?.to_owned())
}

fn group(
    table: &[Mount],
    selected: &BTreeMap<u64, &Path>,
    mut resolve: impl FnMut(DeviceNumber) -> Option<PathBuf>,
) -> Vec<PhysicalDisk> {
    // A writable bind mount can represent a read-only filesystem in the capacity
    // list. For this scan choose a full mount of the same device, and show its
    // actual path before the user starts the scan.
    let representatives: BTreeMap<_, _> = table
        .iter()
        .filter(|m| selected.get(&m.id).copied() == Some(m.target.as_path()))
        .map(|m| (m.device_number, m.id))
        .collect();
    let mut full = BTreeMap::new();
    for mount in table {
        let device = mount.device_number;
        let Some(&selected_id) = representatives.get(&device) else {
            continue;
        };
        if !is_volume(mount) || device.major == 0 || Path::new(&mount.root) != Path::new("/") {
            continue;
        }
        if mount.id == selected_id {
            full.insert(device, (selected_id, mount));
        } else {
            full.entry(device).or_insert((selected_id, mount));
        }
    }
    let mut disks = BTreeMap::<PathBuf, Vec<Partition>>::new();
    for (device, (volume_id, mount)) in full {
        if let Some(parent) = resolve(device) {
            disks.entry(parent).or_default().push(Partition {
                mount_id: mount.id,
                volume_id,
                path: mount.target.clone(),
            });
        }
    }
    disks
        .into_iter()
        .filter(|(_, parts)| parts.len() > 1)
        .filter_map(|(parent, mut partitions)| {
            partitions.sort_by(|a, b| a.path.cmp(&b.path));
            Some(PhysicalDisk {
                name: parent.file_name()?.to_string_lossy().into_owned(),
                partitions,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::parse_mount_table;
    use super::*;

    #[test]
    fn only_direct_siblings_once_even_with_aliases_and_other_disks() {
        let table = parse_mount_table(
            b"1 0 8:1 / / rw - ext4 /dev/root rw\n\
            2 1 8:2 / /data rw - ext4 /dev/other-name rw\n\
            3 1 8:2 / /alias rw - ext4 /dev/other-name rw\n\
            4 1 8:3 /sub /sub rw - ext4 /dev/third rw\n\
            5 1 0:2 / /temp rw - tmpfs tmpfs rw\n\
            6 1 8:4 / /second rw - ext4 /dev/second rw\n\
            7 1 8:5 / /unknown rw - ext4 /dev/unknown rw\n\
            8 1 7:1 / /image rw - ext4 /dev/loop1 rw\n",
        )
        .unwrap();
        let selected = table
            .iter()
            .filter(|m| m.id != 3)
            .map(|m| (m.id, m.target.as_path()))
            .collect();
        let disks = group(&table, &selected, |dev| match dev.minor {
            4 => Some("second".into()),
            5 => None,
            _ => Some("first".into()),
        });
        assert_eq!(disks.len(), 1);
        assert_eq!(disks[0].name, "first");
        assert_eq!(
            disks[0]
                .partitions
                .iter()
                .map(|p| p.mount_id)
                .collect::<Vec<_>>(),
            [1, 2]
        );
    }

    #[test]
    fn a_writable_subfolder_does_not_hide_the_whole_partition() {
        let table = parse_mount_table(
            b"1 0 8:1 / / rw - ext4 /dev/root rw\n\
            2 1 8:2 / /data ro - ext4 /dev/second rw\n\
            3 1 8:2 /project /alias rw - ext4 /dev/second rw\n",
        )
        .unwrap();
        let selected = BTreeMap::from([(1, Path::new("/")), (3, Path::new("/alias"))]);
        let disks = group(&table, &selected, |_| Some("disk".into()));
        let part = &disks[0].partitions[1];
        assert_eq!(part.path, Path::new("/data"));
        assert_eq!(part.volume_id, 3);
        assert_eq!(part.mount_id, 2);
    }
}
