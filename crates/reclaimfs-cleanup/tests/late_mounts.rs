//! Mounts that appear between the preview and the run.
//!
//! Making one needs the right to mount in the process that cleans up. `bwrap` cannot give that where
//! `AppArmor` limits it, as on Ubuntu. `scripts/with-mount-rights.sh` can, with `sudo`, in a mount
//! namespace of its own, so these tests are ignored otherwise.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::path::{Path, PathBuf};

use common::{Folder, snapshot};
use reclaimfs_cleanup::RunReport;
use reclaimfs_core::scan::CancelToken;
use reclaimfs_core::store::journal::ItemState;
use rustix::mount::{UnmountFlags, mount_bind, unmount};

/// A directory mounted over another, until the test is done with it.
struct Cover(PathBuf);

impl Cover {
    fn new(source: &Path, at: &Path) -> Self {
        mount_bind(source.as_os_str(), at.as_os_str())
            .expect("no right to mount: run these tests with scripts/with-mount-rights.sh");
        Self(at.to_path_buf())
    }
}

impl Drop for Cover {
    fn drop(&mut self) {
        // The namespace takes it away otherwise.
        let _ = unmount(self.0.as_os_str(), UnmountFlags::DETACH);
    }
}

/// When the mount appears.
#[derive(Clone, Copy, PartialEq)]
enum When {
    BeforeTheRun,
    /// Before the first item, after everything that is read once per run.
    DuringTheRun,
}

/// Previews the packages of a project, mounts `source` over `at` and runs.
fn run_covered(folder: &Folder, source: &str, at: &str, when: When) -> (RunReport, Cover) {
    let plan = folder.plan(&folder.tree(), &["web-app/node_modules"], &[]);
    let preview = folder.preview(plan);
    let shown = preview.describe();
    assert!(shown.left_out.is_empty(), "{:?}", shown.left_out);
    let approved = preview.approve(&shown.code).unwrap();
    let cover = || Cover::new(&folder.path(source), &folder.path(at));
    let mut covered = (when == When::BeforeTheRun).then(cover);
    let report = folder
        .cleaner()
        .run(approved, &CancelToken::default(), |_| {
            covered.get_or_insert_with(cover);
        })
        .unwrap();
    (report, covered.unwrap())
}

fn assert_skipped(folder: &Folder, report: &RunReport) {
    let states: Vec<_> = report.items.iter().map(|item| item.state).collect();
    assert_eq!(states, [ItemState::Skipped], "{report:?}");
    assert!(!folder.path("data/Trash/files/node_modules").exists());
}

fn folder() -> Folder {
    let parent = std::env::var_os("RECLAIMFS_TEST_TREES")
        .map_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")), PathBuf::from);
    let folder = Folder::new(&parent, "late");
    folder.project("tree/web-app");
    folder
}

/// Over the folder around the item comes one that looks the same.
fn a_mount_over_the_parent(when: When) {
    let folder = folder();
    folder.project("other");
    let parent = folder.path("tree/web-app");
    let (original, other) = (snapshot(&parent), snapshot(&folder.path("other")));

    let (report, cover) = run_covered(&folder, "other", "tree/web-app", when);

    assert_skipped(&folder, &report);
    assert_eq!(snapshot(&parent), other);
    drop(cover);
    assert_eq!(snapshot(&parent), original);
}

#[test]
#[ignore = "needs scripts/with-mount-rights.sh"]
fn a_mount_over_the_parent_after_the_preview_gets_the_item_refused() {
    a_mount_over_the_parent(When::BeforeTheRun);
}

#[test]
#[ignore = "needs scripts/with-mount-rights.sh"]
fn a_mount_over_the_parent_during_the_run_gets_the_item_refused() {
    a_mount_over_the_parent(When::DuringTheRun);
}

#[test]
#[ignore = "needs scripts/with-mount-rights.sh"]
fn a_mount_that_appears_inside_an_item_gets_it_refused() {
    for when in [When::BeforeTheRun, When::DuringTheRun] {
        let folder = folder();
        folder.write("elsewhere/precious", b"0");
        std::fs::create_dir(folder.path("tree/web-app/node_modules/linked")).unwrap();

        let (report, cover) = run_covered(
            &folder,
            "elsewhere",
            "tree/web-app/node_modules/linked",
            when,
        );

        assert_skipped(&folder, &report);
        assert!(folder.path("elsewhere/precious").exists());
        drop(cover);
        assert!(folder.path("tree/web-app/node_modules/b/index.js").exists());
    }
}
