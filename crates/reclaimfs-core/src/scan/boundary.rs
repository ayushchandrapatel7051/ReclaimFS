//! Decides where a scan stops.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::Entry;
use crate::tree::{Boundary, Kind};

/// Everything inside the scanned directory that must not be counted or entered.
#[derive(Debug)]
pub(super) struct Boundaries {
    device: u64,
    mount_points: HashSet<PathBuf>,
    excluded: HashSet<PathBuf>,
    /// Directories that hold a mount point or an excluded entry. A file in any other directory
    /// needs no path, which would be too expensive to build for every one.
    parents: HashSet<PathBuf>,
}

impl Boundaries {
    /// All paths must be canonical. Those that are not below `root` are ignored, so the scanned
    /// directory itself is never a boundary.
    pub(super) fn new(
        root: &Path,
        device: u64,
        mount_points: impl IntoIterator<Item = PathBuf>,
        excluded: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        let is_inside = |path: &PathBuf| path != root && path.starts_with(root);
        let mount_points: HashSet<_> = mount_points.into_iter().filter(is_inside).collect();
        let excluded: HashSet<_> = excluded.into_iter().filter(is_inside).collect();
        let parents = mount_points
            .iter()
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
        let is_in = |set: &HashSet<PathBuf>| path.as_ref().is_some_and(|path| set.contains(path));

        if is_in(&self.mount_points) {
            Some(Boundary::MountPoint)
        } else if is_directory && entry.device != self.device {
            Some(Boundary::OtherFileSystem)
        } else if is_in(&self.excluded) {
            Some(Boundary::Excluded)
        } else {
            None
        }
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

    fn boundaries(mount_points: &[&str], excluded: &[&str]) -> Boundaries {
        Boundaries::new(
            Path::new("/data"),
            1,
            mount_points.iter().map(PathBuf::from),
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
    fn nothing_outside_the_scanned_directory_or_the_directory_itself_counts() {
        let boundaries = boundaries(&["/", "/data", "/other/a"], &["/data"]);
        assert!(boundaries.mount_points.is_empty());
        assert!(boundaries.excluded.is_empty());
        assert!(boundaries.parents.is_empty());
    }
}
