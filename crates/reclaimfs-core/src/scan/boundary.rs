//! Decides where a scan stops.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::{Entry, Mounted};
use crate::tree::{Boundary, Kind};

/// Everything inside the scanned directory that must not be counted or entered.
#[derive(Debug)]
pub(super) struct Boundaries {
    device: u64,
    mount_points: HashMap<PathBuf, Mounted>,
    excluded: HashSet<PathBuf>,
    /// Directories that hold a mount point or an excluded entry. A file in any other directory
    /// needs no path, which would be too expensive to build for every one.
    parents: HashSet<PathBuf>,
}

impl Boundaries {
    /// All paths must be canonical. Those that are not below `root` are ignored, so the scanned
    /// directory itself is never a boundary. The mounts are in the order of the mount table, so that
    /// of several on one path the last one stays, which covers the others.
    pub(super) fn new(
        root: &Path,
        device: u64,
        mounts: impl IntoIterator<Item = (PathBuf, Mounted)>,
        excluded: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        let is_inside = |path: &PathBuf| path != root && path.starts_with(root);
        let mount_points: HashMap<_, _> = mounts
            .into_iter()
            .filter(|(path, _)| is_inside(path))
            .collect();
        let excluded: HashSet<_> = excluded.into_iter().filter(is_inside).collect();
        let parents = mount_points
            .keys()
            .chain(&excluded)
            .filter_map(|path| path.parent().map(Path::to_path_buf))
            .collect();
        Self {
            device,
            mount_points,
            excluded,
            parents,
        }
    }

    /// Why the entry `name` in the directory `parent` is a boundary, if it is one.
    pub(super) fn of(&self, parent: &Path, name: &OsStr, entry: &Entry) -> Option<Boundary> {
        let is_directory = entry.kind == Kind::Directory;
        let path = (is_directory || self.parents.contains(parent)).then(|| parent.join(name));
        let path = path.as_deref();

        if path.is_some_and(|path| self.mount_points.contains_key(path)) {
            Some(Boundary::MountPoint)
        } else if is_directory && entry.device != self.device {
            Some(Boundary::OtherFileSystem)
        } else if path.is_some_and(|path| self.excluded.contains(path)) {
            Some(Boundary::Excluded)
        } else {
            None
        }
    }

    /// What is mounted at `path`, if it is a mount point inside the scanned directory.
    pub(super) fn mounted(&self, path: &Path) -> Option<&Mounted> {
        self.mount_points.get(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: Kind, device: u64) -> Entry {
        Entry {
            kind,
            allocated_bytes: 0,
            apparent_bytes: 0,
            modified: 0,
            device,
            inode: 1,
            links: 1,
        }
    }

    fn mounted(file_system: &str) -> Mounted {
        Mounted {
            device: "/dev/sda1".into(),
            file_system: file_system.to_owned(),
        }
    }

    fn boundaries(mount_points: &[&str], excluded: &[&str]) -> Boundaries {
        Boundaries::new(
            Path::new("/data"),
            1,
            mount_points
                .iter()
                .map(|path| (PathBuf::from(path), mounted("ext4"))),
            excluded.iter().map(PathBuf::from),
        )
    }

    fn of(boundaries: &Boundaries, parent: &str, name: &str, entry: Entry) -> Option<Boundary> {
        boundaries.of(Path::new(parent), OsStr::new(name), &entry)
    }

    #[test]
    fn a_mount_point_comes_before_another_device_and_an_exclusion() {
        let boundaries = boundaries(&["/data/a"], &["/data/a", "/data/b"]);
        let found = |name| of(&boundaries, "/data", name, entry(Kind::Directory, 2));
        assert_eq!(found("a"), Some(Boundary::MountPoint));
        assert_eq!(found("b"), Some(Boundary::OtherFileSystem));
        let same_device = of(&boundaries, "/data", "b", entry(Kind::Directory, 1));
        assert_eq!(same_device, Some(Boundary::Excluded));
    }

    #[test]
    fn files_can_be_mount_points_and_excluded_but_their_device_does_not_count() {
        let boundaries = boundaries(&["/data/web-app/socket"], &["/data/ml-lab/weights"]);
        let file = |parent, name| of(&boundaries, parent, name, entry(Kind::File, 2));
        assert_eq!(file("/data/web-app", "socket"), Some(Boundary::MountPoint));
        assert_eq!(file("/data/ml-lab", "weights"), Some(Boundary::Excluded));
        assert_eq!(file("/data/web-app", "weights"), None);
        assert_eq!(file("/data", "socket"), None);
    }

    #[test]
    fn the_last_mount_on_a_path_is_the_one_that_is_there() {
        let mounts = ["ext4", "tmpfs"].map(|name| (PathBuf::from("/data/a"), mounted(name)));
        let boundaries = Boundaries::new(Path::new("/data"), 1, mounts, []);
        let found = boundaries.mounted(Path::new("/data/a"));
        assert_eq!(found, Some(&mounted("tmpfs")));
        assert_eq!(boundaries.mounted(Path::new("/data/b")), None);
    }

    #[test]
    fn nothing_outside_the_scanned_directory_or_the_directory_itself_counts() {
        let boundaries = boundaries(&["/", "/data", "/other/a"], &["/data"]);
        assert!(boundaries.mount_points.is_empty());
        assert!(boundaries.excluded.is_empty());
        assert!(boundaries.parents.is_empty());
    }
}
