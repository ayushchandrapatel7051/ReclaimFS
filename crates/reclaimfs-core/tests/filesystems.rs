//! What `ReclaimFS` promises on real Btrfs, XFS and ext4 filesystems, checked against what really comes
//! back when the copies are removed.
//!
//! `scripts/with-disk-images.sh` creates the filesystems, sets `RECLAIMFS_DISK_IMAGES` and needs root
//! for that, so these tests are ignored otherwise.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

#[path = "common/du.rs"]
mod du;

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use reclaimfs_core::detect::Reclaimable;
use reclaimfs_core::duplicates::{self, DuplicateReport, Listed, SearchOptions};
use reclaimfs_core::scan::{self, CancelToken, Scan, ScanOptions};

const MIB: u64 = 1024 * 1024;
/// The length of each copy.
const LENGTH: u64 = 8 * MIB;
/// How much the free space may differ from a promise because of the filesystem's own records.
const SLACK: u64 = MIB;
/// How long a filesystem may take to give space back.
const WAIT: Duration = Duration::from_secs(30);

/// A folder of one test on one of the filesystems, removed when the test ends. Only one exists at a
/// time, because the tests measure the free space of the whole filesystem.
struct Folder {
    path: PathBuf,
    _alone: MutexGuard<'static, ()>,
}

impl Folder {
    fn new(file_system: &str, test: &str) -> Self {
        static ALONE: Mutex<()> = Mutex::new(());
        let images = std::env::var_os("RECLAIMFS_DISK_IMAGES").expect(
            "RECLAIMFS_DISK_IMAGES is not set. Run these tests with scripts/with-disk-images.sh cargo \
             test -p reclaimfs-core --test filesystems -- --ignored",
        );
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let name = format!("{test}-{}", std::process::id());
        let path = Path::new(&images).join(file_system).join(name);
        fs::create_dir(&path).unwrap();
        Self {
            path,
            _alone: alone,
        }
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// Writes a file of [`LENGTH`] bytes that no other call with another `seed` writes.
    fn write(&self, name: &str, seed: u64) {
        let mut file = File::create_new(self.join(name)).unwrap();
        file.write_all(&content(seed)).unwrap();
    }

    /// Copies with `cp`, which shares the blocks with `--reflink=always` and does not with `never`.
    fn copy(&self, from: &str, to: &str, reflink: &str) {
        let status = Command::new(gnu_cp())
            .arg(format!("--reflink={reflink}"))
            .arg("--")
            .args([self.join(from), self.join(to)])
            .status()
            .unwrap();
        assert!(status.success(), "cp --reflink={reflink} failed");
    }

    /// Writes everything that is still in memory to the disk. A filesystem gives space back only
    /// then, and only then says where new files lie.
    fn sync(&self) {
        rustix::fs::syncfs(File::open(&self.path).unwrap()).unwrap();
    }

    fn free_bytes(&self) -> u64 {
        let found = rustix::fs::statvfs(&self.path).unwrap();
        found.f_bfree * found.f_frsize
    }

    /// Removes files and checks that the filesystem gets back what was promised.
    #[expect(
        clippy::disallowed_methods,
        reason = "removes files that this test created"
    )]
    fn remove_and_compare(&self, names: &[&str], promise: Reclaimable, really: u64) {
        self.sync();
        let before = self.free_bytes();
        for name in names {
            fs::remove_file(self.join(name)).unwrap();
        }
        let started = Instant::now();
        let freed = loop {
            self.sync();
            let freed = self.free_bytes().saturating_sub(before);
            if freed + SLACK >= really || started.elapsed() > WAIT {
                break freed;
            }
            thread::sleep(Duration::from_millis(200));
        };
        let context = format!("promised {promise:?}, expected {really} bytes, got {freed}");
        assert!(freed + SLACK >= really, "{context}");
        assert!(freed <= really + SLACK, "{context}");
        assert!(freed + SLACK >= promise.bytes().unwrap_or(0), "{context}");
    }

    fn scan(&self, directory: &Path) -> Scan {
        self.sync();
        let cancel = CancelToken::default();
        scan::scan(directory, &ScanOptions::default(), &cancel, |_| {}).unwrap()
    }

    /// What a search finds, which has to be one group.
    fn search(&self) -> DuplicateReport {
        self.search_in(&self.path)
    }

    fn search_in(&self, directory: &Path) -> DuplicateReport {
        let scan = self.scan(directory);
        let options = SearchOptions {
            min_bytes: MIB,
            threads: None,
            now: 0,
        };
        let cancel = CancelToken::default();
        let found = duplicates::find(&scan, &[], &options, None, &cancel, |_| {}).unwrap();
        let everything = Listed {
            offset: 0,
            groups: usize::MAX,
            files: usize::MAX,
        };
        let report = found.report(&scan, &[], everything);
        assert_eq!(report.group_count, 1, "{report:?}");
        report
    }

    /// Compares the size of a scan of this folder with `du`.
    fn compare_with_du(&self) {
        let scan = self.scan(&self.path);
        let totals = du::du(&self.path, false);
        let root = scan.tree.root();
        assert_eq!(
            (root.allocated_bytes(), root.apparent_bytes()),
            (totals.allocated_bytes, totals.apparent_bytes),
            "the scan differs from {}",
            totals.version
        );
    }
}

impl Drop for Folder {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the folder that this test created"
    )]
    fn drop(&mut self) {
        // The filesystem is thrown away anyway.
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Bytes that a filesystem cannot compress or find twice.
fn content(seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..LENGTH / 8)
        .flat_map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()
        })
        .collect()
}

/// Finds GNU `cp`. The one of some systems may share blocks even with `--reflink=never`.
fn gnu_cp() -> &'static str {
    ["gnucp", "cp"]
        .into_iter()
        .find(|program| {
            Command::new(program)
                .arg("--version")
                .output()
                .is_ok_and(|output| {
                    String::from_utf8_lossy(&output.stdout).contains("(GNU coreutils)")
                })
        })
        .expect("these tests need cp from GNU coreutils, as `gnucp` or as `cp`")
}

fn a_shared_copy_promises_nothing(file_system: &str) {
    let folder = Folder::new(file_system, "shared");
    folder.write("original", 1);
    folder.copy("original", "clone", "always");
    let report = folder.search();
    assert_eq!(report.reclaimable, Reclaimable::Exact(0));
    assert!(report.groups[0].files.iter().all(|file| file.shares_space));
    folder.remove_and_compare(&["clone"], report.reclaimable, 0);
}

fn a_separate_copy_promises_its_size(file_system: &str) {
    let folder = Folder::new(file_system, "separate");
    folder.write("original", 2);
    folder.copy("original", "copy", "never");
    let report = folder.search();
    assert_eq!(report.reclaimable, Reclaimable::Exact(LENGTH));
    assert!(report.groups[0].files.iter().all(|file| !file.shares_space));
    folder.remove_and_compare(&["copy"], report.reclaimable, LENGTH);
}

fn shared_and_separate_copies_promise_only_what_is_certain(file_system: &str) {
    let folder = Folder::new(file_system, "mixed");
    folder.write("original", 3);
    folder.copy("original", "clone", "always");
    folder.copy("original", "copy", "never");
    // Whoever keeps the separate copy cannot know that the shared blocks come back.
    assert_eq!(folder.search().reclaimable, Reclaimable::Unknown);
    folder.copy("original", "second copy", "never");
    let report = folder.search();
    assert_eq!(report.reclaimable, Reclaimable::AtLeast(LENGTH));
    // The copy that stays is the worst choice for the promise: the shared blocks come back too.
    folder.remove_and_compare(
        &["original", "clone", "second copy"],
        report.reclaimable,
        2 * LENGTH,
    );
}

/// Overwrites a part of a clone with what it held before, which gives that part blocks of its own.
#[expect(
    clippy::disallowed_methods,
    reason = "changes a file that this test created"
)]
fn a_partly_rewritten_clone(file_system: &str) -> (Folder, DuplicateReport) {
    let folder = Folder::new(file_system, "partly");
    folder.write("original", 4);
    folder.copy("original", "clone", "always");
    folder.sync();
    let start = usize::try_from(2 * MIB).unwrap();
    let end = usize::try_from(4 * MIB).unwrap();
    File::options()
        .write(true)
        .open(folder.join("clone"))
        .unwrap()
        .write_all_at(&content(4)[start..end], 2 * MIB)
        .unwrap();
    let report = folder.search();
    assert!(report.groups[0].files.iter().all(|file| file.shares_space));
    (folder, report)
}

/// The size of the scan has to be right also where files share blocks, have holes or several names.
fn a_scan_measures_like_du(file_system: &str, reflink: &str) {
    let folder = Folder::new(file_system, "du");
    fs::create_dir(folder.join("inner")).unwrap();
    folder.write("original", 5);
    folder.copy("original", "inner/copy", reflink);
    fs::hard_link(folder.join("original"), folder.join("inner/name")).unwrap();
    let sparse = File::create_new(folder.join("sparse")).unwrap();
    sparse.write_all_at(b"end", LENGTH).unwrap();
    drop(sparse);
    assert!(fs::metadata(folder.join("sparse")).unwrap().blocks() * 512 < LENGTH);
    folder.compare_with_du();
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_btrfs_a_shared_copy_promises_nothing() {
    a_shared_copy_promises_nothing("btrfs");
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_btrfs_a_separate_copy_promises_its_size() {
    a_separate_copy_promises_its_size("btrfs");
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_btrfs_a_mix_of_copies_promises_only_what_is_certain() {
    shared_and_separate_copies_promise_only_what_is_certain("btrfs");
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_btrfs_a_partly_rewritten_clone_promises_no_more_than_the_part() {
    let (folder, report) = a_partly_rewritten_clone("btrfs");
    // Btrfs keeps the original in one piece, so which of its blocks come back stays open.
    assert!(
        report.reclaimable.bytes().unwrap_or(0) <= 2 * MIB,
        "{report:?}"
    );
    folder.remove_and_compare(&["clone"], report.reclaimable, 2 * MIB);
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_btrfs_copies_that_a_snapshot_holds_promise_nothing() {
    let folder = Folder::new("btrfs", "snapshot");
    let btrfs = |arguments: &[&str], paths: &[PathBuf]| {
        Command::new("btrfs")
            .args(arguments)
            .args(paths)
            .status()
            .is_ok_and(|status| status.success())
    };
    let (live, snapshot) = (folder.join("live"), folder.join("snapshot"));
    if !btrfs(&["subvolume", "create"], std::slice::from_ref(&live)) {
        // Written directly, so that it shows also when the test passes.
        writeln!(std::io::stderr(), "NOT TESTED: cannot create a subvolume").unwrap();
        return;
    }
    folder.write("live/original", 6);
    folder.copy("live/original", "live/copy", "never");
    folder.sync();
    assert!(btrfs(&["subvolume", "snapshot"], &[live.clone(), snapshot]));
    // A scan stops at subvolumes, so the one with the copies is searched by itself.
    let report = folder.search_in(&live);
    assert_eq!(report.reclaimable.bytes().unwrap_or(0), 0, "{report:?}");
    folder.remove_and_compare(&["live/copy"], report.reclaimable, 0);
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_btrfs_a_scan_measures_like_du() {
    a_scan_measures_like_du("btrfs", "always");
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_xfs_a_shared_copy_promises_nothing() {
    a_shared_copy_promises_nothing("xfs");
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_xfs_a_separate_copy_promises_its_size() {
    a_separate_copy_promises_its_size("xfs");
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_xfs_a_mix_of_copies_promises_only_what_is_certain() {
    shared_and_separate_copies_promise_only_what_is_certain("xfs");
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_xfs_a_partly_rewritten_clone_promises_the_part() {
    let (folder, report) = a_partly_rewritten_clone("xfs");
    assert_eq!(report.reclaimable, Reclaimable::Exact(2 * MIB));
    folder.remove_and_compare(&["clone"], report.reclaimable, 2 * MIB);
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_xfs_a_scan_measures_like_du() {
    a_scan_measures_like_du("xfs", "always");
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_ext4_a_copy_is_a_copy() {
    let folder = Folder::new("ext4", "copy");
    folder.write("original", 7);
    folder.copy("original", "copy", "auto");
    let report = folder.search();
    assert_eq!(report.reclaimable, Reclaimable::Exact(LENGTH));
    folder.remove_and_compare(&["copy"], report.reclaimable, LENGTH);
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_ext4_a_scan_measures_like_du() {
    a_scan_measures_like_du("ext4", "auto");
}
