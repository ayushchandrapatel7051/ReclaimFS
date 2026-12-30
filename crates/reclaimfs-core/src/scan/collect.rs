//! Turns what the walk finds into the scan tree. It runs on one thread.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use super::boundary::Boundaries;
use super::walk::Found;
use super::{Entry, Mounted, Scan, ScanError};
use crate::snapshots;
use crate::tree::{Boundary, Kind, NodeId, TreeBuilder};

pub(super) struct Collector<'a> {
    /// The scanned directory, with symlinks resolved.
    root: PathBuf,
    /// The scanned directory as it was passed in, for errors.
    requested: &'a Path,
    boundaries: Arc<Boundaries>,
    builder: TreeBuilder,
    /// The node of every directory, by the number that the walk gave it.
    directories: Vec<Option<NodeId>>,
    /// Failures that came with a path only. The directories they belong to are looked up at the end,
    /// all together.
    failures: Vec<(PathBuf, io::Error)>,
    unreadable: Vec<(NodeId, io::Error)>,
    marked: HashSet<NodeId>,
    mounted: HashMap<NodeId, Mounted>,
    /// Of the files that are large enough for a snapshot, in the order of their ids.
    inodes: Vec<(NodeId, u64)>,
    vanished_count: u64,
    current_directory: Arc<Path>,
}

impl<'a> Collector<'a> {
    pub(super) fn new(
        root: PathBuf,
        requested: &'a Path,
        root_entry: &Entry,
        boundaries: Arc<Boundaries>,
    ) -> Self {
        Self {
            builder: TreeBuilder::new(root.clone(), root_entry),
            current_directory: Arc::from(root.as_path()),
            root,
            requested,
            boundaries,
            directories: vec![Some(NodeId::ROOT)],
            failures: Vec::new(),
            unreadable: Vec::new(),
            marked: HashSet::new(),
            mounted: HashMap::new(),
            inodes: Vec::new(),
            vanished_count: 0,
        }
    }

    pub(super) fn add(&mut self, found: Found) -> Result<(), ScanError> {
        match found {
            // The scanned directory is in the tree from the start.
            Found::Entry { parent: None, .. } => {}
            Found::Entry {
                directory,
                parent: Some(parent),
                parent_path,
                name,
                entry,
            } => {
                // The walk promises that this cannot happen. If it did, leaving the entry out would
                // make the totals wrong without a sign of it.
                let Some(parent) = self.directories.get(parent).copied().flatten() else {
                    let error = "an entry was found before its directory";
                    return Err(ScanError::Worker(io::Error::other(error)));
                };
                self.current_directory = parent_path;
                match entry {
                    Ok(entry) => {
                        let boundary = self.boundaries.of(&self.current_directory, &name, &entry);
                        let id = self.builder.add(parent, &name, &entry, boundary)?;
                        if entry.kind == Kind::File
                            && boundary.is_none()
                            && entry.allocated_bytes >= snapshots::FILE_BYTES
                        {
                            self.inodes.push((id, entry.inode));
                        }
                        // Only here is a path built, since almost no entry is a mount point.
                        if boundary == Some(Boundary::MountPoint)
                            && let Some(mounted) =
                                self.boundaries.mounted(&self.current_directory.join(&name))
                        {
                            self.mounted.insert(id, mounted.clone());
                        }
                        if let Some(number) = directory
                            && entry.kind == Kind::Directory
                        {
                            if number >= self.directories.len() {
                                self.directories.resize(number + 1, None);
                            }
                            self.directories[number] = Some(id);
                        }
                    }
                    Err(error) => self.failed(parent, error),
                }
            }
            Found::Failed { path: None, error } => return Err(ScanError::Worker(error)),
            Found::Failed {
                path: Some(path),
                error,
            } => self.failures.push((path, error)),
        }
        Ok(())
    }

    fn failed(&mut self, directory: NodeId, error: io::Error) {
        if error.kind() == io::ErrorKind::NotFound {
            self.vanished_count += 1;
        } else if self.marked.insert(directory) {
            self.builder.mark_unreadable(directory);
            self.unreadable.push((directory, error));
        }
    }

    pub(super) fn entries(&self) -> u64 {
        self.builder.len() as u64
    }

    pub(super) fn allocated_bytes(&self) -> u64 {
        self.builder.allocated_so_far()
    }

    /// The directory that held the last entry.
    pub(super) fn current_directory(&self) -> &Path {
        &self.current_directory
    }

    /// The result of a scan that started at `started`.
    pub(super) fn finish(mut self, started: Instant) -> Result<Scan, ScanError> {
        let mut failures = std::mem::take(&mut self.failures);
        // Nothing was found because the directory could not be listed. An empty result would look
        // like an empty directory.
        if self.builder.len() == 1
            && let Some(index) = failures.iter().position(|(path, _)| *path == self.root)
        {
            return Err(ScanError::Root {
                path: self.requested.to_path_buf(),
                source: failures.swap_remove(index).1,
            });
        }
        if !failures.is_empty() {
            // A directory that could not be listed is marked itself. A name that could not be read
            // is not in the tree, so the directory that holds it is marked.
            let paths = failures.iter().map(|(path, _)| path.as_path());
            let directories = self.builder.deepest_directories(paths);
            for (directory, (_, error)) in directories.into_iter().zip(failures) {
                self.failed(directory, error);
            }
        }
        let tree = self.builder.finish();
        // Only now is it known which name of a hard-linked file carries its size.
        self.inodes
            .retain(|&(id, _)| !tree.node(id).is_counted_elsewhere());
        Ok(Scan {
            tree,
            unreadable: self.unreadable,
            mounted: self.mounted,
            file_system: None,
            volume_used_bytes: None,
            vanished_count: self.vanished_count,
            elapsed: started.elapsed(),
            left_out: self.boundaries.left_out(),
            inodes: self.inodes,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    fn entry(kind: Kind) -> Entry {
        Entry {
            kind,
            allocated_bytes: 4096,
            apparent_bytes: 0,
            modified: 0,
            device: 1,
            inode: 1,
            links: 1,
            owned: true,
        }
    }

    fn found(
        parent_path: &str,
        parent: usize,
        name: &str,
        directory: Option<usize>,
        entry: io::Result<Entry>,
    ) -> Found {
        Found::Entry {
            directory,
            parent: Some(parent),
            parent_path: Arc::from(Path::new(parent_path)),
            name: OsString::from(name),
            entry,
        }
    }

    fn failed(path: &str, kind: io::ErrorKind, reason: &str) -> Found {
        Found::Failed {
            path: Some(path.into()),
            error: io::Error::new(kind, reason),
        }
    }

    fn collect(items: Vec<Found>) -> Result<Scan, ScanError> {
        let boundaries = Arc::new(Boundaries::new(Path::new("/data"), 1, [], [], Vec::new()));
        let mut collector = Collector::new(
            "/data".into(),
            Path::new("/data"),
            &entry(Kind::Directory),
            boundaries,
        );
        for item in items {
            collector.add(item)?;
        }
        collector.finish(Instant::now())
    }

    /// Two directories with the same name in different places, numbered out of order.
    fn directories() -> Vec<Found> {
        let directory = || Ok(entry(Kind::Directory));
        vec![
            found("/data", 0, "web-app", Some(2), directory()),
            found("/data", 0, "ml-lab", Some(1), directory()),
            found("/data/web-app", 2, "cache", Some(3), directory()),
            found("/data/ml-lab", 1, "cache", Some(4), directory()),
        ]
    }

    /// The directories that could not be read and the reasons, sorted by path.
    fn unreadable(scan: &Scan) -> Vec<(PathBuf, String)> {
        let mut unreadable: Vec<_> = scan
            .unreadable
            .iter()
            .map(|(id, error)| (scan.tree.node(*id).path(), error.to_string()))
            .collect();
        unreadable.sort();
        unreadable
    }

    #[test]
    fn a_failure_marks_the_directory_at_its_path_once() {
        let denied = io::ErrorKind::PermissionDenied;
        let mut items = directories();
        items.push(failed("/data/ml-lab/cache", denied, "first"));
        items.push(failed("/data/ml-lab/cache", denied, "second"));
        let scan = collect(items).unwrap();
        assert_eq!(
            unreadable(&scan),
            [(PathBuf::from("/data/ml-lab/cache"), "first".to_owned())],
        );
        assert_eq!(scan.vanished_count, 0);
        assert!(!scan.tree.root().is_complete());
    }

    #[test]
    fn a_name_that_cannot_be_read_marks_the_directory_that_holds_it() {
        let denied = io::ErrorKind::PermissionDenied;
        let mut items = directories();
        items.push(failed("/data/web-app/cache/file", denied, "no type"));
        items.push(found(
            "/data/ml-lab",
            1,
            "file",
            None,
            Err(io::Error::new(denied, "no lstat")),
        ));
        let scan = collect(items).unwrap();
        assert_eq!(
            unreadable(&scan),
            [
                (PathBuf::from("/data/ml-lab"), "no lstat".to_owned()),
                (PathBuf::from("/data/web-app/cache"), "no type".to_owned()),
            ],
        );
    }

    #[test]
    fn what_vanished_is_counted_and_not_reported() {
        let gone = io::ErrorKind::NotFound;
        let mut items = directories();
        items.push(failed("/data/web-app/cache", gone, "gone"));
        items.push(found(
            "/data",
            0,
            "file",
            None,
            Err(io::Error::new(gone, "gone")),
        ));
        let scan = collect(items).unwrap();
        assert!(scan.unreadable.is_empty());
        assert_eq!(scan.vanished_count, 2);
        assert!(scan.tree.root().is_complete());
    }

    #[test]
    fn a_mount_point_names_what_is_mounted_there() {
        let mounted = Mounted {
            mount_id: 10,
            device: "/dev/sdb1".into(),
            file_system: "ext4".into(),
        };
        let mounts = [(PathBuf::from("/data/web-app/disk"), mounted.clone())];
        let boundaries = Arc::new(Boundaries::new(
            Path::new("/data"),
            1,
            mounts,
            [],
            Vec::new(),
        ));
        let mut collector = Collector::new(
            "/data".into(),
            Path::new("/data"),
            &entry(Kind::Directory),
            boundaries,
        );
        let mut items = directories();
        items.push(found(
            "/data/web-app",
            2,
            "disk",
            None,
            Ok(entry(Kind::Directory)),
        ));
        for item in items {
            collector.add(item).unwrap();
        }
        let scan = collector.finish(Instant::now()).unwrap();

        let found: Vec<_> = scan
            .mounted
            .iter()
            .map(|(id, mounted)| (scan.tree.node(*id).path(), mounted))
            .collect();
        assert_eq!(found, [(PathBuf::from("/data/web-app/disk"), &mounted)]);
    }

    #[test]
    fn a_dead_thread_and_an_entry_without_a_directory_fail_the_scan() {
        let mut items = directories();
        items.push(Found::Failed {
            path: None,
            error: io::Error::other("filesystem worker panicked"),
        });
        assert!(matches!(collect(items), Err(ScanError::Worker(_))));

        let mut items = directories();
        items.push(found("/data/x", 9, "file", None, Ok(entry(Kind::File))));
        assert!(matches!(collect(items), Err(ScanError::Worker(_))));
    }

    #[test]
    fn a_scanned_directory_that_cannot_be_listed_is_an_error() {
        let denied = io::ErrorKind::PermissionDenied;
        let result = collect(vec![failed("/data", denied, "denied")]);
        assert!(matches!(result, Err(ScanError::Root { .. })));

        // Listing that broke off half way still has a result, marked as incomplete.
        let items = vec![
            found("/data", 0, "file", None, Ok(entry(Kind::File))),
            failed("/data", denied, "broke off"),
        ];
        let scan = collect(items).unwrap();
        assert_eq!(scan.unreadable.len(), 1);
        assert!(!scan.tree.root().is_complete());
    }
}
