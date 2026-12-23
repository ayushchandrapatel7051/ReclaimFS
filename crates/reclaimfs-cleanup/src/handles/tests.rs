#![expect(
    clippy::disallowed_methods,
    reason = "the tests change files that they created"
)]

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::Path;

use reclaimfs_core::volumes::{self, MountPoint};
use rustix::fs::{Mode, OFlags, mkdirat, openat};
use rustix::io::Errno;

use super::{Identity, Mounts, explain, open_directory};
use crate::testing::World;

fn mount(id: u64, target: &str) -> MountPoint {
    MountPoint {
        id,
        target: target.into(),
        file_system: "ext4".to_owned(),
        read_only: false,
    }
}

#[test]
fn the_mount_of_a_path_is_the_last_of_the_deepest_above_it() {
    let mounts = Mounts(vec![
        mount(1, "/"),
        mount(2, "/data"),
        mount(3, "/data"),
        mount(4, "/data/web-app"),
    ]);
    let cases = [
        ("/home/user", 1),
        ("/data", 3),
        ("/data/ml-lab", 3),
        ("/database", 1),
        ("/data/web-app/src", 4),
    ];
    for (path, id) in cases {
        assert_eq!(mounts.of(Path::new(path)).unwrap().id, id, "{path}");
    }
    // As in a changed root that is no mount of its own.
    let without_root = Mounts(vec![mount(2, "/data")]);
    assert!(without_root.of(Path::new("/home/user")).is_none());
}

#[test]
fn only_a_plain_absolute_path_without_symlinks_is_opened() {
    let world = World::new();
    symlink("web-app", world.path("data/link")).unwrap();
    let mounts = Mounts::read().unwrap();
    assert!(open_directory(&mounts, &world.path("data/web-app/src")).is_ok());
    for path in [
        world.path("data/link/src"),
        world.path("data/link"),
        world.path("data/web-app/../web-app/src"),
        "data/web-app".into(),
    ] {
        assert!(open_directory(&mounts, &path).is_err(), "{path:?}");
    }
}

/// `/proc` is a mount on every Linux system.
#[test]
fn a_list_of_mounts_that_is_out_of_date_opens_nothing() {
    let path = Path::new("/proc/sys");
    let now = volumes::mount_points().unwrap();
    assert!(open_directory(&Mounts(now.clone()), path).is_ok());

    // Something was mounted on it after the list was read.
    let without: Vec<_> = now
        .iter()
        .filter(|mount| !mount.target.starts_with("/proc"))
        .cloned()
        .collect();
    assert!(open_directory(&Mounts(without), path).is_err());

    // What is mounted there now is not what was listed.
    let mut other = now;
    for mount in &mut other {
        if mount.target == Path::new("/proc") {
            mount.id += 1_000_000;
        }
    }
    let error = open_directory(&Mounts(other), path).unwrap_err();
    assert_eq!(error.to_string(), "what is mounted there has changed");
}

#[test]
fn a_folder_deeper_than_the_longest_path_is_reached() {
    let world = World::new();
    let name = "n".repeat(200);
    let mut path = world.path("data");
    let flags = OFlags::RDONLY | OFlags::DIRECTORY;
    let mut directory = openat(rustix::fs::CWD, &path, flags, Mode::empty()).unwrap();
    for _ in 0..30 {
        mkdirat(&directory, &name, Mode::from_raw_mode(0o700)).unwrap();
        directory = openat(&directory, &name, flags, Mode::empty()).unwrap();
        path.push(&name);
    }
    assert!(fs::metadata(&path).is_err(), "too long for one call");
    let opened = open_directory(&Mounts::read().unwrap(), &path).unwrap();
    assert_eq!(
        Identity::of_open(opened).unwrap().inode,
        Identity::of_open(directory).unwrap().inode
    );
}

#[test]
fn the_way_up_leads_to_where_a_folder_is_now() {
    let world = World::new();
    world.write("data/one/two/three/file", b"1");
    let mounts = Mounts::read().unwrap();
    let at = |path: &str| {
        let open = open_directory(&mounts, &world.path(path)).unwrap();
        Identity::of_open(open).unwrap()
    };
    let open = open_directory(&mounts, &world.path("data/one/two/three")).unwrap();
    let above = |levels| Identity::above(&open, levels).unwrap();
    assert!(above(0).is_same_place(&at("data/one/two/three")));
    assert!(above(1).is_same_place(&at("data/one/two")));
    assert!(above(3).is_same_place(&at("data")));
    fs::rename(world.path("data/one/two"), world.path("two")).unwrap();
    assert!(above(1).is_same_place(&at("two")));
    assert!(!above(3).is_same_place(&at("data")));
}

#[test]
fn the_way_up_can_be_longer_than_a_path() {
    let world = World::new();
    let flags = OFlags::RDONLY | OFlags::DIRECTORY;
    let top = openat(rustix::fs::CWD, world.path("data"), flags, Mode::empty()).unwrap();
    let mut directory = top.try_clone().unwrap();
    for _ in 0..3_000 {
        mkdirat(&directory, "d", Mode::from_raw_mode(0o700)).unwrap();
        directory = openat(&directory, "d", flags, Mode::empty()).unwrap();
    }
    let top = Identity::of_open(top).unwrap();
    for (levels, is_top) in [
        (2_666, false),
        (2_999, false),
        (3_000, true),
        (3_001, false),
    ] {
        let found = Identity::above(&directory, levels).unwrap();
        assert_eq!(found.is_same_place(&top), is_top, "{levels}");
    }
}

#[test]
fn a_system_without_the_calls_is_told_what_it_needs() {
    let old = explain(Errno::NOSYS);
    assert_eq!(old.kind(), io::ErrorKind::Unsupported);
    assert!(old.to_string().contains("Linux 5.8"), "{old}");
    assert_eq!(explain(Errno::NOENT).kind(), io::ErrorKind::NotFound);
}
