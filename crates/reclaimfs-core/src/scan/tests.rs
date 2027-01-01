//! Scans of real directories: `/dev`, which has mount points in it, and trees built here.

use std::fs::{self, File};
use std::io::Write;
use std::sync::atomic::AtomicUsize;

use super::*;
use crate::snapshots;
use crate::tree::Boundary;

/// A new directory under the temporary directory. It is removed again when the test ends.
struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NUMBER: AtomicUsize = AtomicUsize::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("reclaimfs-scan-{}-{number}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }

    /// Creates directories with empty files in them.
    fn fill(&self, directories: usize, files: usize) {
        for directory in 0..directories {
            let directory = self.0.join(directory.to_string());
            fs::create_dir(&directory).unwrap();
            for file in 0..files {
                File::create_new(directory.join(file.to_string())).unwrap();
            }
        }
    }
}

impl Drop for Fixture {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the directory that this test created"
    )]
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn run(root: &Path, options: &ScanOptions) -> Result<Scan, ScanError> {
    scan(root, options, &CancelToken::default(), |_| {})
}

#[test]
fn a_disk_result_is_not_a_single_partition() {
    let fixture = Fixture::new();
    let part = run(&fixture.0, &ScanOptions::default()).unwrap();
    let cancel = CancelToken::default();
    let (disk, _) = combine_partitions("disk", vec![part], true, &cancel).unwrap();
    assert!(matches!(
        combine_partitions("disk", vec![disk], true, &cancel),
        Err(ScanError::NestedDisk)
    ));
}

#[test]
fn mount_points_stay_in_the_tree_and_are_not_entered() {
    let scan = run(Path::new("/dev"), &ScanOptions::default()).unwrap();
    let mount_points: Vec<_> = volumes::mounts()
        .unwrap()
        .into_iter()
        .map(|mount| mount.target)
        .filter(|path| path.parent() == Some(Path::new("/dev")))
        .collect();
    assert!(!mount_points.is_empty(), "nothing is mounted below /dev");
    for node in scan.tree.root().children() {
        if mount_points.contains(&node.path()) {
            assert_eq!(node.boundary(), Some(Boundary::MountPoint));
            assert_eq!(node.children().count(), 0);
            assert_eq!(node.allocated_bytes(), 0);
        }
    }
    let found = scan
        .tree
        .nodes()
        .filter(|node| node.boundary() == Some(Boundary::MountPoint))
        .count();
    assert!(found > 0);
}

#[test]
fn excluded_entries_stay_in_the_tree_without_size_or_contents() {
    let fixture = Fixture::new();
    fixture.fill(2, 3);
    let options = ScanOptions {
        excluded: vec![fixture.0.join("0"), fixture.0.join("1/2")],
        ..ScanOptions::default()
    };
    let scan = run(&fixture.0, &options).unwrap();
    assert_eq!(scan.tree.root().file_count(), 2);
    let excluded: Vec<_> = scan
        .tree
        .nodes()
        .filter(|node| node.boundary() == Some(Boundary::Excluded))
        .collect();
    assert_eq!(excluded.len(), 2);
    assert!(excluded.iter().all(|node| node.children().count() == 0));
    assert_eq!(scan.report(0).excluded_count, 2);
}

#[test]
fn an_excluded_name_is_left_out_wherever_it_is_but_not_the_scanned_directory_itself() {
    let fixture = Fixture::new();
    fixture.fill(3, 3);
    let options = ScanOptions {
        excluded_names: vec!["2".parse().unwrap()],
        ..ScanOptions::default()
    };
    let report = run(&fixture.0, &options).unwrap().report(0);
    // The directory 2, and the file 2 in each of the others.
    assert_eq!((report.excluded_count, report.file_count), (3, 4));
    let report = run(&fixture.0.join("2"), &options).unwrap().report(0);
    assert_eq!((report.excluded_count, report.file_count), (1, 2));
}

#[test]
fn every_number_of_threads_finds_the_same() {
    let fixture = Fixture::new();
    fixture.fill(50, 20);
    for threads in [1, 8] {
        let options = ScanOptions {
            threads: NonZeroUsize::new(threads),
            ..ScanOptions::default()
        };
        let report = run(&fixture.0, &options).unwrap().report(0);
        assert_eq!((report.file_count, report.directory_count), (1000, 51));
        assert!(report.complete);
    }
}

#[test]
fn progress_is_reported_at_once_and_counts_up() {
    let fixture = Fixture::new();
    fixture.fill(2, 3);
    let mut reports = Vec::new();
    scan(
        &fixture.0,
        &ScanOptions::default(),
        &CancelToken::default(),
        |progress| reports.push(progress),
    )
    .unwrap();
    assert_eq!(reports[0].entries, 1);
    assert_eq!(reports[0].current_directory, fixture.0);
    assert_eq!(reports[0].fraction, None);
    assert!(reports.is_sorted_by_key(|report| report.entries));
}

#[test]
fn a_fraction_needs_the_whole_filesystem() {
    let mounts = volumes::mounts().unwrap();
    let fixture = Fixture::new();
    assert_eq!(used_inodes(&mounts, &fixture.0), None);
    // `/dev` is a filesystem of its own that counts its inodes.
    assert!(used_inodes(&mounts, Path::new("/dev")).is_some());
}

#[test]
fn the_used_space_of_a_volume_needs_the_whole_filesystem() {
    let mounts = volumes::mounts().unwrap();
    let fixture = Fixture::new();
    assert_eq!(volume_used_bytes(&mounts, &fixture.0), None);
    assert!(volume_used_bytes(&mounts, Path::new("/dev")).is_some());

    // A scan carries the figure with it.
    let scan = run(Path::new("/dev"), &ScanOptions::default()).unwrap();
    assert!(scan.volume_used_bytes.is_some());
    let scan = run(&fixture.0, &ScanOptions::default()).unwrap();
    assert_eq!(scan.volume_used_bytes, None);
}

#[test]
fn cancelling_before_the_start_reports_nothing() {
    let cancel = CancelToken::default();
    cancel.cancel();
    let mut reports = 0;
    let result = scan(Path::new("/dev"), &ScanOptions::default(), &cancel, |_| {
        reports += 1;
    });
    assert!(matches!(result, Err(ScanError::Cancelled)));
    assert_eq!(reports, 0);
}

#[test]
fn cancelling_from_a_progress_report_stops_the_scan() {
    let fixture = Fixture::new();
    fixture.fill(2, 3);
    let cancel = CancelToken::default();
    let result = scan(&fixture.0, &ScanOptions::default(), &cancel, |_| {
        cancel.cancel();
    });
    assert!(matches!(result, Err(ScanError::Cancelled)));
}

#[test]
fn a_root_that_cannot_be_listed_is_an_error() {
    // Only root may list this, and it exists on every Linux system.
    let root = Path::new("/proc/1/fd");
    if fs::read_dir(root).is_ok() {
        return;
    }
    let result = run(root, &ScanOptions::default());
    assert!(matches!(result, Err(ScanError::Root { .. })), "{result:?}");
}

#[test]
fn only_filesystems_that_never_share_blocks_are_ruled_out() {
    let fixture = Fixture::new();
    let mut scan = run(&fixture.0, &ScanOptions::default()).unwrap();
    for (file_system, can_share) in [
        (Some("ext4"), false),
        (Some("tmpfs"), false),
        (Some("vfat"), false),
        (Some("btrfs"), true),
        (Some("xfs"), true),
        // What lies below these is not known.
        (Some("nfs4"), true),
        (Some("overlay"), true),
        (Some("fuse.sshfs"), true),
        (None, true),
    ] {
        scan.file_system = file_system.map(str::to_owned);
        assert_eq!(scan.can_share_blocks(), can_share, "{file_system:?}");
    }
}

#[test]
fn the_inodes_of_the_files_that_a_snapshot_holds_are_those_of_the_files() {
    let fixture = Fixture::new();
    let large = usize::try_from(snapshots::FILE_BYTES).unwrap();
    let write = |path: &str, length| {
        let mut file = File::create_new(fixture.0.join(path)).unwrap();
        file.write_all(&vec![1; length]).unwrap();
    };
    fixture.fill(2, 3);
    write("0/large", large);
    write("1/large", large);
    write("large", large);
    write("small", large / 2);
    // Only the first of the two names carries the size.
    fs::hard_link(fixture.0.join("large"), fixture.0.join("1/linked")).unwrap();

    for threads in [1, 8] {
        let options = ScanOptions {
            threads: NonZeroUsize::new(threads),
            ..ScanOptions::default()
        };
        let scan = run(&fixture.0, &options).unwrap();
        let mut found = Vec::new();
        for node in scan.tree.nodes() {
            if let Some(inode) = scan.inode(node.id()) {
                assert_eq!(inode, fs::symlink_metadata(node.path()).unwrap().ino());
                found.push(node.path().strip_prefix(&fixture.0).unwrap().to_path_buf());
            }
        }
        found.sort();
        assert_eq!(found, ["0/large", "1/large", "1/linked"].map(PathBuf::from));
        assert_eq!(scan.inodes.len(), found.len());
    }
}
