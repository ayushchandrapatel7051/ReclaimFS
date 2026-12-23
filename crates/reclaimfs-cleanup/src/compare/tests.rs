#![expect(
    clippy::disallowed_methods,
    reason = "the tests change files that they created"
)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use reclaimfs_core::scan::CancelToken;
use rustix::fs::{CWD, FileType, Mode, mknodat};

use super::{BLOCK, is_in_trash, with_stays};
use crate::checks::hold;
use crate::handles::Mounts;
use crate::testing::World;

const COPY: &str = "data/copy";
const STAYS: &str = "data/kept/original";

/// Longer than two blocks, and different in the last one only if asked.
fn content(last: u8) -> Vec<u8> {
    let mut bytes = vec![7; 2 * BLOCK + 100];
    *bytes.last_mut().unwrap() = last;
    bytes
}

fn sample() -> World {
    let world = World::new();
    world.write(COPY, &content(1));
    world.write(STAYS, &content(1));
    world
}

/// Holds the copy, changes something, and compares.
fn compare(world: &World, stays: &str, after_hold: impl Fn(&World)) -> Result<(), String> {
    let mounts = Mounts::read().unwrap();
    let source = world.path(COPY);
    let cancel = CancelToken::default();
    let held = hold(&mounts, &source, &cancel).unwrap();
    after_hold(world);
    let items = [source.clone(), world.path("data/web-app/node_modules")];
    with_stays(&mounts, &held, &source, &world.path(stays), &items, &cancel)
}

#[test]
fn a_copy_with_the_same_content_passes() {
    let world = sample();
    assert_eq!(compare(&world, STAYS, |_| {}), Ok(()));
}

#[test]
fn a_copy_that_does_not_really_stay_is_refused() {
    // What happens before the comparison, the path of the copy that stays, a part of the reason.
    type Case = (&'static str, fn(&World), &'static str, &'static str);
    let cases: [Case; 10] = [
        (
            "other content in the last block",
            |w| fs::write(w.path(STAYS), content(2)).unwrap(),
            STAYS,
            "not the same as",
        ),
        (
            "another length",
            |w| fs::write(w.path(STAYS), b"1").unwrap(),
            STAYS,
            "not the same as",
        ),
        (
            "gone",
            |w| fs::remove_file(w.path(STAYS)).unwrap(),
            STAYS,
            "is gone",
        ),
        (
            "a symlink to it",
            |w| symlink("original", w.path("data/kept/link")).unwrap(),
            "data/kept/link",
            "no longer a file",
        ),
        (
            "a symlink on the way",
            |w| symlink("kept", w.path("data/way")).unwrap(),
            "data/way/original",
            "cannot be reached",
        ),
        (
            "a pipe",
            |w| {
                let mode = Mode::from_raw_mode(0o600);
                mknodat(CWD, w.path("data/pipe"), FileType::Fifo, mode, 0).unwrap();
            },
            "data/pipe",
            "no longer a file",
        ),
        (
            "another name of the same file",
            |w| fs::hard_link(w.path(COPY), w.path("data/again")).unwrap(),
            "data/again",
            "only one copy",
        ),
        ("the item itself", |_| {}, COPY, "to be removed as well"),
        (
            "inside another item",
            |w| w.write("data/web-app/node_modules/original", &content(1)),
            "data/web-app/node_modules/original",
            "to be removed as well",
        ),
        (
            "in a trash",
            |w| w.write("data/.Trash-1000/files/original", &content(1)),
            "data/.Trash-1000/files/original",
            "trash folder",
        ),
    ];
    for (what, change, stays, reason) in cases {
        let world = sample();
        change(&world);
        let found = compare(&world, stays, |_| {}).unwrap_err();
        assert!(found.contains(reason), "{what}: {found}");
    }
}

#[test]
fn a_change_of_the_copy_after_it_was_checked_is_noticed() {
    let world = sample();
    let found = compare(&world, STAYS, |world| {
        fs::write(world.path(COPY), content(1)).unwrap();
    });
    assert!(found.unwrap_err().contains("changed"));
}

#[test]
fn a_cancelled_comparison_does_not_pass() {
    let world = sample();
    let mounts = Mounts::read().unwrap();
    let source = world.path(COPY);
    let cancel = CancelToken::default();
    let held = hold(&mounts, &source, &cancel).unwrap();
    cancel.cancel();
    let found = with_stays(&mounts, &held, &source, &world.path(STAYS), &[], &cancel);
    assert_eq!(found, Err("It was cancelled.".to_owned()));
}

#[test]
fn only_folders_that_are_named_like_a_trash_count_as_one() {
    let cases = [
        ("/home/user/.local/share/Trash/files/a", true),
        ("/data/.Trash/1000/files/a", true),
        ("/data/.Trash-1000/files/a", true),
        ("/data/trash/a", false),
        ("/data/Trash-old/a", false),
        ("/data/.Trash-old/a", false),
        ("/data/.Trash-/a", false),
        // A file, not a folder around it.
        ("/data/Trash", false),
    ];
    for (path, expected) in cases {
        assert_eq!(is_in_trash(&PathBuf::from(path)), expected, "{path}");
    }
}
