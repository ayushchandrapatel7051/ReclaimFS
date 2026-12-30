//! Decides where a scan stops.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::{Entry, Mounted, NamePattern};
use crate::tree::{Boundary, Kind};

/// Everything inside the scanned directory that must not be counted or entered.
#[derive(Debug)]
pub(super) struct Boundaries {
    device: u64,
    mount_points: HashMap<PathBuf, Mounted>,
    excluded: HashSet<PathBuf>,
    excluded_names: Vec<NamePattern>,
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
        excluded_names: Vec<NamePattern>,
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
            excluded_names,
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
        } else if path.is_some_and(|path| self.excluded.contains(path))
            || self
                .excluded_names
                .iter()
                .any(|pattern| pattern.matches(name))
        {
            Some(Boundary::Excluded)
        } else {
            None
        }
    }

    /// A hash of what the options leave out below the scanned directory, whatever its order.
    pub(super) fn left_out(&self) -> [u8; 32] {
        // Written in one way: a path that does not exist can still end in a slash, for example.
        let paths: Vec<PathBuf> = self
            .excluded
            .iter()
            .map(|path| path.components().collect())
            .collect();
        let paths = paths.iter().map(|path| path.as_os_str().as_bytes());
        let names = self
            .excluded_names
            .iter()
            .map(|pattern| pattern.as_str().as_bytes());
        let mut hasher = blake3::Hasher::new();
        for (list, mut entries) in [
            (b"path", paths.collect::<Vec<_>>()),
            (b"name", names.collect()),
        ] {
            entries.sort_unstable();
            entries.dedup();
            for entry in entries {
                hasher.update(list);
                // With its length, so that two entries are never taken for one.
                hasher.update(&(entry.len() as u64).to_le_bytes());
                hasher.update(entry);
            }
        }
        *hasher.finalize().as_bytes()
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
            owned: true,
        }
    }

    fn mounted(file_system: &str) -> Mounted {
        Mounted {
            mount_id: 10,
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
            Vec::new(),
        )
    }

    fn of(boundaries: &Boundaries, parent: &str, name: &str, entry: Entry) -> Option<Boundary> {
        boundaries.of(Path::new(parent), OsStr::new(name), &entry)
    }

    /// The hash of what these exclusions leave out below `root`.
    fn left_out(root: &str, paths: &[&str], names: &[&str]) -> [u8; 32] {
        let names = names.iter().map(|name| name.parse().unwrap()).collect();
        let excluded = paths.iter().map(PathBuf::from);
        Boundaries::new(Path::new(root), 1, [], excluded, names).left_out()
    }

    #[test]
    fn the_same_exclusions_have_the_same_hash_however_they_are_written() {
        let expected = left_out("/data", &["/data/a", "/data/b"], &["*.iso", "tmp"]);
        for (paths, names) in [
            (&["/data/b", "/data/a"][..], &["tmp", "*.iso"][..]),
            (&["/data/a", "/data/b", "/data/a"], &["*.iso", "tmp", "tmp"]),
            (&["/data/a/", "/data/./b"], &["*.iso", "tmp"]),
            // Outside the scanned directory, or the directory itself, they leave out nothing.
            (
                &["/data/a", "/data/b", "/other", "/data", "/"],
                &["*.iso", "tmp"],
            ),
        ] {
            assert_eq!(
                left_out("/data", paths, names),
                expected,
                "{paths:?} {names:?}"
            );
        }
    }

    #[test]
    fn other_exclusions_have_another_hash() {
        // With an empty root, a relative path can have the same text as a name.
        let lists: [(&[&str], &[&str]); 8] = [
            (&[], &[]),
            (&["a"], &[]),
            (&[], &["a"]),
            (&["a"], &["a"]),
            (&["ab"], &[]),
            (&["a", "b"], &[]),
            (&[], &["ab"]),
            (&[], &["a", "b"]),
        ];
        let hashes: HashSet<_> = lists
            .iter()
            .map(|(paths, names)| left_out("", paths, names))
            .collect();
        assert_eq!(hashes.len(), lists.len());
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
    fn a_name_is_left_out_everywhere_but_a_mount_point_stays_one() {
        let mut boundaries = boundaries(&["/data/old.iso"], &[]);
        boundaries.excluded_names = vec!["*.iso".parse().unwrap()];
        let found = |parent, name, kind| of(&boundaries, parent, name, entry(kind, 1));
        for parent in ["/data", "/data/web-app"] {
            assert_eq!(found(parent, "a.iso", Kind::File), Some(Boundary::Excluded));
            assert_eq!(found(parent, "a.txt", Kind::File), None);
        }
        let mounted = found("/data", "old.iso", Kind::Directory);
        assert_eq!(mounted, Some(Boundary::MountPoint));
    }

    #[test]
    fn the_last_mount_on_a_path_is_the_one_that_is_there() {
        let mounts = ["ext4", "tmpfs"].map(|name| (PathBuf::from("/data/a"), mounted(name)));
        let boundaries = Boundaries::new(Path::new("/data"), 1, mounts, [], Vec::new());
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
