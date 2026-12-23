//! A second volume, and a mount where it must not be. `bwrap` builds them without root, and they exist
//! only for the processes inside it. Each test starts itself again in the sandbox, where it does the
//! work. Mounts that appear later are in `late_mounts.rs`.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Folder, done, snapshot};

/// The folder of the test, set for the process inside the sandbox.
const SANDBOX: &str = "RECLAIMFS_SANDBOX";

/// Runs `inside` in a sandbox. At each of the paths in `volumes`, a directory of the folder is mounted,
/// which makes it a volume of its own with lasting inode numbers. `prepare` runs before, outside of it.
fn sandboxed(
    test: &str,
    volumes: &[&str],
    prepare: impl FnOnce(&Folder),
    inside: impl FnOnce(&Folder),
) {
    if let Some(folder) = std::env::var_os(SANDBOX) {
        return inside(&Folder::of(PathBuf::from(folder)));
    }
    let parent = std::env::var_os("RECLAIMFS_TEST_TREES")
        .map_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")), PathBuf::from);
    let folder = Folder::new(&parent, "mounts");
    prepare(&folder);
    let mut bwrap = Command::new("bwrap");
    bwrap.args(["--dev-bind", "/", "/"]);
    for (number, at) in volumes.iter().enumerate() {
        let (source, at) = (folder.path(&format!("source-{number}")), folder.path(at));
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir_all(&at).unwrap();
        bwrap.arg("--bind").args([source, at]);
    }
    let output = bwrap
        .arg("--")
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", test, "--ignored", "--nocapture"])
        .env(SANDBOX, folder.root())
        .env("HOME", folder.path("home"))
        .env("XDG_DATA_HOME", folder.path("data"))
        .env("XDG_CONFIG_HOME", folder.path("config"))
        .output()
        .unwrap();
    let printed = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && printed.contains("1 passed"),
        "{printed}{errors}"
    );
}

/// Whether something is mounted at this path, which a test makes sure of before it relies on it.
fn is_mounted(path: &Path) -> bool {
    let table = std::fs::read_to_string("/proc/self/mountinfo").unwrap();
    table
        .lines()
        .any(|line| line.split(' ').nth(4).map(Path::new) == Some(path))
}

/// The name of the trash at the top of a volume.
fn volume_trash() -> String {
    format!(".Trash-{}", rustix::process::geteuid().as_raw())
}

/// The project is on the volume `volume`, and the folder of the test holds the home trash. With `data`
/// among the volumes, that one is on a mount of its own as well.
fn goes_to_the_trash_there(test: &str, volumes: &[&str]) {
    sandboxed(
        test,
        volumes,
        |_| {},
        |folder| {
            let top = folder.path("volume");
            assert!(volumes.iter().all(|at| is_mounted(&folder.path(at))));
            std::fs::create_dir_all(folder.path("data/reclaimfs")).unwrap();
            folder.project("volume/web-app");
            let packages = folder.path("volume/web-app/node_modules");
            let before = snapshot(&packages);
            let move_it = || folder.trash(folder.plan(&top, &["web-app/node_modules"], &[]));

            let items = move_it();
            let in_trash = top.join(volume_trash()).join("files/node_modules");
            assert_eq!(snapshot(&in_trash), before);
            assert!(!folder.path("data/Trash").exists());
            let restore = folder.cleaner().preview_restore(&items, false, false);
            done(&folder.run(restore.unwrap()));
            assert_eq!(snapshot(&packages), before);

            folder.purge(&move_it());
            assert!(!packages.exists() && !in_trash.exists());
        },
    );
}

#[test]
#[ignore = "needs bwrap"]
fn an_item_on_a_second_volume_goes_to_the_trash_there() {
    goes_to_the_trash_there(
        "an_item_on_a_second_volume_goes_to_the_trash_there",
        &["volume"],
    );
}

#[test]
#[ignore = "needs bwrap"]
fn the_home_trash_on_another_mount_of_the_same_filesystem_is_not_used() {
    goes_to_the_trash_there(
        "the_home_trash_on_another_mount_of_the_same_filesystem_is_not_used",
        &["volume", "data"],
    );
}

#[test]
#[ignore = "needs bwrap"]
fn a_bind_mount_inside_an_item_gets_it_refused() {
    sandboxed(
        "a_bind_mount_inside_an_item_gets_it_refused",
        &["tree/web-app/node_modules/linked"],
        |folder| folder.project("tree/web-app"),
        |folder| {
            let packages = folder.path("tree/web-app/node_modules");
            assert!(is_mounted(&packages.join("linked")));
            folder.write("tree/web-app/node_modules/linked/precious", b"0");
            let before = snapshot(&packages);

            let plan = folder.plan(&folder.tree(), &["web-app/node_modules"], &[]);
            let preview = folder.preview(plan).describe();

            assert!(preview.items.is_empty(), "{preview:?}");
            let reasons = preview.left_out[0].reasons.join(" ");
            assert!(reasons.contains("mounted"), "{reasons}");
            assert_eq!(snapshot(&packages), before);
        },
    );
}
