//! Moving to the trash, putting back and removing for good on real ext4, XFS and Btrfs. The journal is
//! on another volume, so each image has its own trash.
//!
//! `scripts/with-disk-images.sh` creates the filesystems and sets `RECLAIMFS_DISK_IMAGES`, so these
//! tests are ignored otherwise.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::fs;
use std::path::Path;

use common::{Folder, done, snapshot};

fn goes_to_the_trash_of_its_volume_and_back(file_system: &str) {
    let images = std::env::var_os("RECLAIMFS_DISK_IMAGES").expect(
        "RECLAIMFS_DISK_IMAGES is not set. Run these tests with scripts/with-disk-images.sh cargo \
         test -p reclaimfs-cleanup --test filesystems -- --ignored",
    );
    let top = Path::new(&images).join(file_system);
    // The journal and the home directory stay here, the project is on the image.
    let folder = Folder::new(Path::new(env!("CARGO_TARGET_TMPDIR")), file_system);
    let project = Folder::new(&top, "volume");
    project.project("tree/web-app");
    let packages = project.path("tree/web-app/node_modules");
    let before = snapshot(&packages);
    let trash = top.join(format!(".Trash-{}", rustix::process::geteuid().as_raw()));
    let move_it = || {
        let plan = folder.plan(&project.tree(), &["web-app/node_modules"], &[]);
        let items = folder.trash(plan);
        assert!(!packages.exists());
        assert!(!folder.path("data/Trash").exists());
        items
    };

    let items = move_it();
    let in_trash = trash.join("files/node_modules");
    assert_eq!(snapshot(&in_trash), before);

    let cleaner = folder.cleaner();
    let restore = cleaner.preview_restore(&items, false, false).unwrap();
    done(&folder.run(restore));
    assert_eq!(snapshot(&packages), before);
    assert!(!in_trash.exists());

    folder.purge(&move_it());
    assert!(!in_trash.exists() && !packages.exists());
    assert!(!trash.join("info/node_modules.trashinfo").exists());
    assert!(fs::read_dir(trash.join("files")).unwrap().next().is_none());
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_ext4_an_item_goes_to_the_trash_of_its_volume_and_back() {
    goes_to_the_trash_of_its_volume_and_back("ext4");
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_xfs_an_item_goes_to_the_trash_of_its_volume_and_back() {
    goes_to_the_trash_of_its_volume_and_back("xfs");
}

#[test]
#[ignore = "needs scripts/with-disk-images.sh"]
fn on_btrfs_an_item_goes_to_the_trash_of_its_volume_and_back() {
    goes_to_the_trash_of_its_volume_and_back("btrfs");
}
