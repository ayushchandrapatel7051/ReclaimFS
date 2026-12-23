#![expect(
    clippy::disallowed_methods,
    reason = "the tests change files that they created"
)]

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use reclaimfs_core::scan::CancelToken;
use rustix::fs::{CWD, FileType, Mode, XattrFlags, mknodat, setxattr};

use super::acl::{self, Entry, Tag};
use super::{Accounts, allows_others, hold, is_private_group};
use crate::handles::{Identity, Mounts};
use crate::testing::{MODULES, World};

const NOBODY: u32 = u32::MAX;

#[test]
fn only_an_own_group_with_nobody_else_in_it_is_private() {
    let me = "anna:x:1000:1000::/home/anna:/bin/sh\n";
    let own = "anna:x:1000:\n";
    // Passwd, group file, group asked about, private.
    let cases: &[(&str, &str, u32, bool)] = &[
        (me, own, 1000, true),
        (me, "anna:x:1000:anna\n", 1000, true),
        (me, "anna:x:1000:anna,ben\n", 1000, false),
        (me, "anna:x:1000:ben\n", 1000, false),
        // Another user has it as their first group.
        (
            "anna:x:1000:1000:::\nben:x:1001:1000:::\n",
            own,
            1000,
            false,
        ),
        (
            "ben:x:1001:1000:::\nanna:x:1000:1000:::\n",
            own,
            1000,
            false,
        ),
        // Empty, but not the group of this user.
        (me, "staff:x:50:\n", 50, false),
        (me, "staff:x:50:anna\n", 50, false),
        // An account that is not in the list, for example from a network.
        ("ben:x:1001:1001:::\n", own, 1000, false),
        ("", own, 1000, false),
        // A group that is not in the list, or not readable as one.
        (me, "", 1000, false),
        (me, "anna:x:1000\n", 1000, false),
        // Two groups with the same number.
        (me, "anna:x:1000:\nother:x:1000:ben\n", 1000, false),
    ];
    for &(users, groups, group, expected) in cases {
        let accounts = Accounts {
            users: users.to_owned(),
            groups: groups.to_owned(),
        };
        assert_eq!(
            is_private_group(group, 1000, &accounts),
            expected,
            "{users:?} {groups:?} {group}"
        );
    }
}

/// The value of the attribute, from tags, permissions and ids.
fn list(lines: &[(u16, u16, u32)]) -> Vec<u8> {
    let mut value = 2_u32.to_le_bytes().to_vec();
    for &(tag, permissions, id) in lines {
        value.extend(tag.to_le_bytes());
        value.extend(permissions.to_le_bytes());
        value.extend(id.to_le_bytes());
    }
    value
}

const OWNER: (u16, u16, u32) = (0x01, 7, NOBODY);
const OWNING_GROUP: (u16, u16, u32) = (0x04, 5, NOBODY);
const OTHER: (u16, u16, u32) = (0x20, 5, NOBODY);

fn mask(permissions: u16) -> (u16, u16, u32) {
    (0x10, permissions, NOBODY)
}

#[test]
fn an_access_control_list_is_read_line_by_line() {
    let value = list(&[OWNER, (0x02, 6, 1001), OWNING_GROUP, mask(7), OTHER]);
    let entry = |tag, permissions, id| Entry {
        tag,
        permissions,
        id,
    };
    let expected = vec![
        entry(Tag::Owner, 7, NOBODY),
        entry(Tag::User, 6, 1001),
        entry(Tag::OwningGroup, 5, NOBODY),
        entry(Tag::Mask, 7, NOBODY),
        entry(Tag::Other, 5, NOBODY),
    ];
    assert_eq!(acl::parse(&value), Some(expected));
}

#[test]
fn a_list_that_is_not_understood_is_refused() {
    let good = list(&[OWNER, OWNING_GROUP, OTHER]);
    assert!(acl::parse(&good).is_some());
    let mut other_version = good.clone();
    other_version[0] = 3;
    let cases = [
        ("empty", Vec::new()),
        ("only a version", list(&[])),
        ("another version", other_version),
        ("cut off", good[..good.len() - 1].to_vec()),
        (
            "unknown tag",
            list(&[OWNER, OWNING_GROUP, OTHER, (0x40, 7, 1)]),
        ),
        (
            "unknown permissions",
            list(&[OWNER, OWNING_GROUP, (0x20, 8, NOBODY)]),
        ),
        ("no line for others", list(&[OWNER, OWNING_GROUP])),
        ("two owners", list(&[OWNER, OWNER, OWNING_GROUP, OTHER])),
        (
            "a name without a mask",
            list(&[OWNER, (0x02, 6, 1), OWNING_GROUP, OTHER]),
        ),
    ];
    for (what, value) in cases {
        assert_eq!(acl::parse(&value), None, "{what}");
    }
}

#[test]
fn others_can_write_if_the_mode_or_the_list_lets_them() {
    let world = World::new();
    let parent =
        fs::File::open(world.path("data")).expect("the directory of the test can be opened");
    let base = Identity::of_open(&parent).unwrap();
    let (me, mine, shared) = (1000, 1000, 50);
    let allows = |mode: u16, group: u32, value: Option<Vec<u8>>| {
        let identity = Identity {
            mode: 0o040_000 | mode,
            group,
            ..base
        };
        let entries = value.map(|value| acl::parse(&value).unwrap());
        allows_others(&identity, entries.as_deref(), me, |group| group == mine)
    };
    assert!(!allows(0o755, shared, None));
    assert!(!allows(0o775, mine, None));
    assert!(allows(0o775, shared, None));
    assert!(allows(0o757, mine, None));
    assert!(allows(0o1777, mine, None));

    let named = |tag, permissions, id, limit, owning: u16, other: u16| {
        Some(list(&[
            OWNER,
            (tag, permissions, id),
            (0x04, owning, NOBODY),
            mask(limit),
            (0x20, other, NOBODY),
        ]))
    };
    // The mode shows the mask as the group bits.
    let cases = [
        ("another user", named(0x02, 6, 1001, 7, 5, 5), true),
        (
            "another user, who only reads",
            named(0x02, 5, 1001, 7, 5, 5),
            false,
        ),
        (
            "another user, limited by the mask",
            named(0x02, 6, 1001, 5, 5, 5),
            false,
        ),
        ("the user", named(0x02, 6, me, 7, 5, 5), false),
        ("another group", named(0x08, 6, shared, 7, 5, 5), true),
        ("the own group", named(0x08, 6, mine, 7, 5, 5), false),
        (
            "the owning group, which is shared",
            named(0x02, 5, 1001, 7, 6, 5),
            true,
        ),
        (
            "everybody, whatever the mask says",
            named(0x02, 5, 1001, 5, 5, 6),
            true,
        ),
    ];
    for (what, value, expected) in cases {
        let group = shared;
        assert_eq!(allows(0o775, group, value), expected, "{what}");
    }
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

/// Lets one more user read, or also write. The id is one that nobody running the tests has.
fn give_list(path: &Path, permissions: u16) {
    let value = list(&[
        OWNER,
        (0x02, permissions, 60_000),
        OWNING_GROUP,
        mask(7),
        OTHER,
    ]);
    setxattr(path, acl::ATTRIBUTE, &value, XattrFlags::empty()).unwrap();
}

fn held(world: &World, path: &str) -> Result<(), String> {
    let mounts = Mounts::read().unwrap();
    hold(&mounts, &world.path(path), &CancelToken::default()).map(drop)
}

#[test]
fn an_item_is_refused_if_others_can_change_it_or_the_folder_around_it() {
    const PARENT: &str = "data/web-app";
    const FILE: &str = "data/web-app/src/index.js";
    // What is changed, how, the item, and whether it may still be touched.
    type Case = (&'static str, &'static str, fn(&Path), &'static str, bool);
    let cases: [Case; 9] = [
        (
            "the own group writes",
            PARENT,
            |p| set_mode(p, 0o775),
            MODULES,
            true,
        ),
        (
            "everybody writes around it",
            PARENT,
            |p| set_mode(p, 0o757),
            MODULES,
            false,
        ),
        (
            "sticky and open",
            PARENT,
            |p| set_mode(p, 0o1777),
            MODULES,
            false,
        ),
        (
            "a list to read around it",
            PARENT,
            |p| give_list(p, 5),
            MODULES,
            true,
        ),
        (
            "a list to write around it",
            PARENT,
            |p| give_list(p, 7),
            MODULES,
            false,
        ),
        (
            "everybody writes the folder",
            MODULES,
            |p| set_mode(p, 0o757),
            MODULES,
            false,
        ),
        (
            "a list to write the folder",
            MODULES,
            |p| give_list(p, 7),
            MODULES,
            false,
        ),
        (
            "everybody writes the file",
            FILE,
            |p| set_mode(p, 0o646),
            FILE,
            false,
        ),
        (
            "a list to read the file",
            FILE,
            |p| give_list(p, 4),
            FILE,
            true,
        ),
    ];
    for (what, changed, change, item, allowed) in cases {
        let world = World::new();
        set_mode(&world.path(PARENT), 0o755);
        change(&world.path(changed));
        let result = held(&world, item);
        assert_eq!(result.is_ok(), allowed, "{what}: {result:?}");
    }
}

#[test]
fn only_folders_and_files_can_be_items() {
    let world = World::new();
    symlink("index.js", world.path("data/web-app/src/link")).unwrap();
    let pipe = world.path("data/web-app/src/pipe");
    mknodat(CWD, &pipe, FileType::Fifo, Mode::from_raw_mode(0o600), 0).unwrap();
    assert_eq!(held(&world, "data/web-app/src/index.js"), Ok(()));
    for name in ["link", "pipe"] {
        let reason = held(&world, &format!("data/web-app/src/{name}")).unwrap_err();
        assert_eq!(reason, "It is not a folder or a file.", "{name}");
    }
}

#[test]
fn a_cancelled_check_and_a_missing_item_say_so() {
    let world = World::new();
    let mounts = Mounts::read().unwrap();
    let cancel = CancelToken::default();
    cancel.cancel();
    let reason = hold(&mounts, &world.path(MODULES), &cancel).unwrap_err();
    assert_eq!(reason, "It was cancelled.");
    let reason = held(&world, "data/web-app/gone").unwrap_err();
    assert_eq!(reason, "It is not there any more.");
}
