//! What a plan says comes back, against what `du` and the filesystem say once the items are gone, on
//! real ext4, XFS and Btrfs. The removal goes through the public interface: trash, then purge.
//!
//! `scripts/with-disk-images.sh` creates the filesystems and sets `RECLAIMFS_DISK_IMAGES`, so these
//! tests are ignored otherwise.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;
#[path = "../../reclaimfs-core/tests/common/du.rs"]
mod du;
#[expect(dead_code, reason = "only the places and the files are needed here")]
#[path = "../../reclaimfs-core/tests/detectors/samples.rs"]
mod samples;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use common::Folder;
use reclaimfs_core::detect::Reclaimable;
use reclaimfs_core::plan::{Plan, Subject};
use samples::SAMPLES;

const MIB: u64 = 1024 * 1024;
/// How much the free space may differ from a promise because of the records of the filesystem, the
/// journal and the trash.
const SLACK: u64 = MIB;
/// How long a filesystem may take to give space back.
const WAIT: Duration = Duration::from_secs(20);

/// One test at a time, because the free space belongs to the whole filesystem.
fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn image(file_system: &str) -> PathBuf {
    let images = std::env::var_os("RECLAIMFS_DISK_IMAGES").expect(
        "RECLAIMFS_DISK_IMAGES is not set. Run these tests with scripts/with-disk-images.sh cargo \
         test -p reclaimfs-cleanup --test prediction -- --ignored",
    );
    Path::new(&images).join(file_system)
}

fn sync(folder: &Folder) {
    rustix::fs::syncfs(File::open(folder.root()).unwrap()).unwrap();
}

fn free_bytes(folder: &Folder) -> u64 {
    let found = rustix::fs::statvfs(folder.root()).unwrap();
    found.f_bfree * found.f_frsize
}

/// Removes what is in the plan and returns by how much `du` of the tree went down.
///
/// Not counted is what the folders around the items shrink by: XFS gives blocks of a folder back once
/// it has fewer entries, which is no part of an item.
fn remove(folder: &Folder, plan: Plan) -> u64 {
    let around: BTreeSet<PathBuf> = plan
        .items()
        .iter()
        .filter_map(|item| item.path.parent().map(Path::to_path_buf))
        .collect();
    let measure = || {
        sync(folder);
        let total = du::du(&folder.tree(), false).allocated_bytes;
        let own = around
            .iter()
            .map(|path| fs::metadata(path).unwrap().blocks() * 512);
        total - own.sum::<u64>()
    };
    let before = measure();
    let items = folder.trash(plan);
    folder.purge(&items);
    before - measure()
}

/// What is wrong about a promise, if anything.
fn broken(promise: Reclaimable, freed: u64) -> Option<String> {
    let holds = match promise {
        Reclaimable::Exact(bytes) => freed == bytes,
        Reclaimable::AtLeast(bytes) => freed >= bytes,
        Reclaimable::AtMost(bytes) => freed <= bytes,
        Reclaimable::Unknown => true,
    };
    (!holds).then(|| format!("promised {promise:?}, du says {freed}"))
}

fn samples(folder: &Folder) {
    let tree = folder.tree();
    let root = tree.to_str().unwrap();
    for (path, text) in SAMPLES.iter().flat_map(|sample| sample.files) {
        let text = text.replace("{root}", root);
        folder.write(&format!("tree/{path}"), text.as_bytes());
    }
}

fn every_sample_alone_gives_back_what_was_promised(file_system: &str) {
    let _alone = alone();
    let folder = Folder::new(&image(file_system), "samples");
    samples(&folder);
    let wrong: Vec<_> = SAMPLES
        .iter()
        .filter_map(|sample| {
            let plan = folder.plan(&folder.tree(), &[sample.path], &[]);
            assert_eq!(plan.items().len(), 1, "{}: {plan:?}", sample.path);
            let promise = plan.reclaimable();
            broken(promise, remove(&folder, plan)).map(|what| format!("{}: {what}", sample.path))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn all_samples_together_give_back_what_was_promised(file_system: &str) {
    let _alone = alone();
    let folder = Folder::new(&image(file_system), "together");
    samples(&folder);
    let paths: Vec<_> = SAMPLES.iter().map(|sample| sample.path).collect();
    let plan = folder.plan(&folder.tree(), &paths, &[]);
    assert_eq!(plan.items().len(), SAMPLES.len(), "{:?}", plan.left_out());
    let promise = plan.reclaimable();
    let freed = remove(&folder, plan);
    assert_eq!(broken(promise, freed), None);
}

/// Bytes that a filesystem cannot compress or find twice.
fn content(seed: u64, length: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..length.div_ceil(8))
        .flat_map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()
        })
        .collect()
}

/// Copies with GNU `cp`, which shares the blocks with `--reflink=always` and does not with `never`.
fn copy(folder: &Folder, from: &str, to: &str, reflink: &str) {
    let program = ["gnucp", "cp"]
        .into_iter()
        .find(|program| Command::new(program).arg("--version").output().is_ok())
        .unwrap();
    let status = Command::new(program)
        .arg(format!("--reflink={reflink}"))
        .arg("--")
        .args([folder.path(from), folder.path(to)])
        .status()
        .unwrap();
    assert!(status.success(), "cp --reflink={reflink} failed");
}

/// Removes what is in the plan and compares the promise with both `du` and the free space.
///
/// `records` is what the filesystem may give back for its own records of the files, on top.
fn compare(folder: &Folder, plan: Plan, records: u64) {
    let promise = plan.reclaimable();
    let of_copies = plan
        .items()
        .iter()
        .any(|item| matches!(item.subject, Subject::Copy { .. }));
    sync(folder);
    let free_before = free_bytes(folder);
    let by_du = remove(folder, plan);
    let freed = freed_since(folder, free_before, promise.certain_bytes());
    let context = format!("promised {promise:?}, du says {by_du}, the filesystem gave {freed}");
    if let Some(bytes) = promise.certain_bytes() {
        assert!(freed + SLACK >= bytes, "{context}");
    }
    match promise {
        Reclaimable::Exact(bytes) | Reclaimable::AtMost(bytes) => {
            assert!(freed <= bytes + SLACK + records, "{context}");
            // `du` adds up the same sizes as a plan for findings. It does not know that copies can share
            // their blocks.
            if !of_copies {
                assert_eq!(by_du, bytes, "{context}");
            }
        }
        // The lower limit was checked above.
        Reclaimable::AtLeast(_) | Reclaimable::Unknown => {}
    }
}

/// By how much the free space has grown, once it reaches what is certain or does not grow any more.
fn freed_since(folder: &Folder, before: u64, certain: Option<u64>) -> u64 {
    let started = Instant::now();
    let mut last = None;
    loop {
        sync(folder);
        let freed = free_bytes(folder).saturating_sub(before);
        let is_done = certain.map_or(last == Some(freed), |bytes| freed + SLACK >= bytes);
        if is_done || started.elapsed() > WAIT {
            return freed;
        }
        last = Some(freed);
        thread::sleep(Duration::from_millis(500));
    }
}

/// Packages with a large file, a file with two names, one of them outside, and a sparse file.
fn large_packages_give_back_what_was_promised(file_system: &str) {
    let _alone = alone();
    let folder = Folder::new(&image(file_system), "large");
    folder.project("tree/web-app");
    let packages = "tree/web-app/node_modules/b";
    folder.write(&format!("{packages}/large"), &content(1, 8 * MIB));
    folder.write("tree/kept", &content(2, 4 * MIB));
    fs::hard_link(
        folder.path("tree/kept"),
        folder.path(&format!("{packages}/linked")),
    )
    .unwrap();
    let sparse = File::create_new(folder.path(&format!("{packages}/sparse"))).unwrap();
    sparse.write_all_at(b"end", 64 * MIB).unwrap();
    sparse.sync_all().unwrap();
    let plan = folder.plan(&folder.tree(), &["web-app/node_modules"], &[]);
    compare(&folder, plan, 0);
}

/// pnpm clones files out of its store where the filesystem can, so they share their blocks with it.
fn packages_that_share_blocks_promise_no_more_than_comes_back(file_system: &str) {
    let _alone = alone();
    let folder = Folder::new(&image(file_system), "cloned");
    folder.write("tree/store/file", &content(3, 8 * MIB));
    for (path, text) in [
        ("package.json", r#"{"dependencies": {}}"#),
        ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
        ("node_modules/.modules.yaml", "layoutVersion: 5\n"),
        ("node_modules/.pnpm/lock.yaml", "lockfileVersion: '9.0'\n"),
    ] {
        folder.write(&format!("tree/site/{path}"), text.as_bytes());
    }
    let reflink = if file_system == "ext4" {
        "never"
    } else {
        "always"
    };
    copy(
        &folder,
        "tree/store/file",
        "tree/site/node_modules/.pnpm/file",
        reflink,
    );
    let plan = folder.plan(&folder.tree(), &["site/node_modules"], &[]);
    compare(&folder, plan, 0);
}

/// Btrfs keeps files this small with its records, while `du` counts a whole block for each.
fn many_small_files_promise_no_more_than_comes_back(file_system: &str) {
    let _alone = alone();
    let folder = Folder::new(&image(file_system), "small");
    folder.project("tree/web-app");
    for number in 0..3000_u32 {
        let path = folder.path(&format!("tree/web-app/node_modules/b/{number}"));
        let mut file = File::create_new(path).unwrap();
        file.write_all(&content(u64::from(number), 1000)).unwrap();
    }
    let plan = folder.plan(&folder.tree(), &["web-app/node_modules"], &[]);
    // XFS frees the record of each file with it.
    compare(&folder, plan, 3000 * 1024);
}

/// The duplicates of the search: which copies there are, which are picked and what is promised.
#[derive(Clone, Copy)]
enum Copies {
    Separate,
    Cloned,
    Mixed,
    PartlyRewritten,
}

#[expect(
    clippy::disallowed_methods,
    reason = "changes a file that this test created"
)]
fn duplicates_promise_no_more_than_comes_back(file_system: &str, copies: Copies) {
    let _alone = alone();
    let folder = Folder::new(&image(file_system), "copies");
    let original = content(4, 8 * MIB);
    folder.write("tree/original", &original);
    let picked: &[&str] = match copies {
        Copies::Separate => {
            copy(&folder, "tree/original", "tree/copy", "never");
            &["copy"]
        }
        Copies::Cloned => {
            copy(&folder, "tree/original", "tree/clone", "always");
            &["clone"]
        }
        Copies::Mixed => {
            copy(&folder, "tree/original", "tree/clone", "always");
            copy(&folder, "tree/original", "tree/copy", "never");
            copy(&folder, "tree/original", "tree/second", "never");
            &["original", "clone", "second"]
        }
        Copies::PartlyRewritten => {
            copy(&folder, "tree/original", "tree/clone", "always");
            sync(&folder);
            // The same bytes again, which gives this part blocks of its own.
            let part = &original[2 << 20..4 << 20];
            let clone = File::options().write(true).open(folder.path("tree/clone"));
            clone.unwrap().write_all_at(part, 2 * MIB).unwrap();
            &["clone"]
        }
    };
    sync(&folder);
    let plan = folder.plan(&folder.tree(), &[], picked);
    assert_eq!(plan.items().len(), picked.len(), "{:?}", plan.left_out());
    if let Copies::Separate = copies {
        assert_eq!(plan.reclaimable(), Reclaimable::Exact(8 * MIB));
    }
    compare(&folder, plan, 0);
}

/// One module for each filesystem, with the same tests in each.
macro_rules! on {
    ($module:ident, $file_system:literal) => {
        mod $module {
            #[test]
            #[ignore = "needs scripts/with-disk-images.sh"]
            fn every_sample_alone() {
                super::every_sample_alone_gives_back_what_was_promised($file_system);
            }

            #[test]
            #[ignore = "needs scripts/with-disk-images.sh"]
            fn all_samples_together() {
                super::all_samples_together_give_back_what_was_promised($file_system);
            }

            #[test]
            #[ignore = "needs scripts/with-disk-images.sh"]
            fn large_packages() {
                super::large_packages_give_back_what_was_promised($file_system);
            }

            #[test]
            #[ignore = "needs scripts/with-disk-images.sh"]
            fn packages_that_share_blocks() {
                super::packages_that_share_blocks_promise_no_more_than_comes_back($file_system);
            }

            #[test]
            #[ignore = "needs scripts/with-disk-images.sh"]
            fn many_small_files() {
                super::many_small_files_promise_no_more_than_comes_back($file_system);
            }

            #[test]
            #[ignore = "needs scripts/with-disk-images.sh"]
            fn a_separate_copy() {
                super::duplicates_promise_no_more_than_comes_back(
                    $file_system,
                    super::Copies::Separate,
                );
            }
        }
    };
}

on!(on_ext4, "ext4");
on!(on_xfs, "xfs");
on!(on_btrfs, "btrfs");

/// ext4 cannot clone.
#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn cloned_copies_promise_no_more_than_comes_back() {
    for file_system in ["xfs", "btrfs"] {
        for copies in [Copies::Cloned, Copies::Mixed, Copies::PartlyRewritten] {
            duplicates_promise_no_more_than_comes_back(file_system, copies);
        }
    }
}
