#![expect(
    clippy::disallowed_methods,
    reason = "the tests change files that they created"
)]

use std::ffi::OsStr;
use std::fs::{self, File, Permissions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Command;

use reclaimfs_core::scan::CancelToken;
use rustix::fs::{CWD, FileType, Mode, mknodat};

use super::{Fingerprint, fingerprint};
use crate::handles::{Identity, Mounts, open_parent};
use crate::testing::{MODULES, World};

fn of(path: &Path) -> io::Result<Fingerprint> {
    let mounts = Mounts::read().unwrap();
    let (parent, name) = open_parent(&mounts, path).unwrap();
    let identity = Identity::of(&parent, name)?;
    fingerprint(&parent, name, &identity, &CancelToken::default())
}

#[test]
fn every_change_inside_changes_the_fingerprint() {
    type Change = (&'static str, fn(&Path));
    let changes: [Change; 6] = [
        ("an empty folder more", |item| {
            fs::create_dir(item.join("b/empty")).unwrap();
        }),
        ("a file under another name", |item| {
            fs::rename(item.join("b/index.js"), item.join("b/other.js")).unwrap();
        }),
        ("a file in another folder", |item| {
            fs::rename(item.join("b/index.js"), item.join("index.js")).unwrap();
        }),
        // The time of the last change says nothing for a file with several names.
        ("permissions of a file with two names", |item| {
            fs::set_permissions(item.join("b/shared"), Permissions::from_mode(0o700)).unwrap();
        }),
        ("permissions of a folder", |item| {
            fs::set_permissions(item.join("b"), Permissions::from_mode(0o700)).unwrap();
        }),
        ("permissions of the item", |item| {
            fs::set_permissions(item, Permissions::from_mode(0o700)).unwrap();
        }),
    ];
    for (what, change) in changes {
        let world = World::new();
        let item = world.path(MODULES);
        world.write("data/shared", b"1");
        fs::hard_link(world.path("data/shared"), item.join("b/shared")).unwrap();
        let before = of(&item).unwrap();
        change(&item);
        let after = of(&item).unwrap();
        assert_ne!(after.exact, before.exact, "{what}");
        assert_ne!(after.lasting, before.lasting, "{what}");
    }
}

#[test]
fn the_last_other_name_of_a_file_counts_only_for_a_short_time() {
    let world = World::new();
    let item = world.path(MODULES);
    world.write("data/shared", b"1");
    fs::hard_link(world.path("data/shared"), item.join("b/shared")).unwrap();
    let before = of(&item).unwrap();
    fs::remove_file(world.path("data/shared")).unwrap();
    let after = of(&item).unwrap();
    assert_ne!(after.exact, before.exact);
    assert_eq!(after.lasting, before.lasting);
}

#[test]
fn moving_the_item_or_removing_another_name_of_a_shared_file_changes_nothing() {
    let world = World::new();
    let item = world.path(MODULES);
    world.write("data/shared", b"1");
    fs::hard_link(world.path("data/shared"), item.join("b/shared")).unwrap();
    fs::hard_link(world.path("data/shared"), world.path("data/third")).unwrap();
    let before = of(&item).unwrap();
    fs::remove_file(world.path("data/third")).unwrap();
    assert_eq!(of(&item).unwrap(), before);
    let moved = world.path("data/moved");
    fs::rename(&item, &moved).unwrap();
    assert_eq!(of(&moved).unwrap(), before);
}

/// Neither is opened, so nothing can wait for the other end of a pipe.
#[test]
fn pipes_sockets_links_and_names_that_are_not_text_are_only_looked_at() {
    let world = World::new();
    let item = world.path(MODULES);
    let before = of(&item).unwrap();
    for (name, kind) in [("pipe", FileType::Fifo), ("socket", FileType::Socket)] {
        mknodat(CWD, item.join(name), kind, Mode::from_raw_mode(0o600), 0).unwrap();
    }
    symlink("/", item.join("everything")).unwrap();
    File::create_new(item.join(OsStr::from_bytes(b"caf\xe9"))).unwrap();
    let with_them = of(&item).unwrap();
    assert_ne!(with_them, before);
    assert_eq!(of(&item).unwrap(), with_them);
}

/// Linux mounts other filesystems in `/sys/fs`, which is not a mount point itself.
#[test]
fn something_mounted_inside_is_noticed_without_any_list() {
    let top = File::open("/sys").unwrap();
    let name = OsStr::new("fs");
    let identity = Identity::of(&top, name).unwrap();
    let error = fingerprint(&top, name, &identity, &CancelToken::default()).unwrap_err();
    assert_eq!(error.to_string(), "another volume is mounted in it");
}

#[test]
fn it_can_be_cancelled() {
    let world = World::new();
    let mounts = Mounts::read().unwrap();
    let path = world.path(MODULES);
    let (parent, name) = open_parent(&mounts, &path).unwrap();
    let identity = Identity::of(&parent, name).unwrap();
    let cancel = CancelToken::default();
    cancel.cancel();
    let error = fingerprint(&parent, name, &identity, &cancel).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
}

/// Runs itself again with room for few open files.
#[test]
fn many_folders_need_no_more_open_files_than_a_few() {
    const INSIDE: &str = "RECLAIMFS_TEST_FEW_FILES";
    if std::env::var_os(INSIDE).is_none() {
        let name = std::thread::current().name().unwrap().to_owned();
        let status = Command::new("prlimit")
            .arg("--nofile=64")
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", &name])
            .env(INSIDE, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let world = World::new();
    let item = world.path(MODULES);
    for number in 0..200 {
        fs::create_dir_all(item.join(format!("{number}/a/b"))).unwrap();
    }
    of(&item).unwrap();
}
