//! The trash of the desktop, by the FreeDesktop.org specification, so that items show up there too.
//!
//! An item always goes to a trash on its own mount. Nothing is ever copied to another one.
//!
//! `directorysizes`, the cache of folder sizes in a trash, is left alone. The specification only asks for
//! it. Updating it means replacing a file, which this crate never does, and a desktop that finds no entry
//! for a folder measures it itself.

use std::ffi::{OsStr, OsString};
use std::fmt::Write;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use rustix::fs::{Access, AtFlags, OFlags};
use rustix::io::Errno;

use crate::checks::check_parent;
use crate::handles::{Identity, Mounts, open_directory, open_in, open_parent, top_of};
use crate::{Checked, act};

/// How the file with the old place of an item ends.
const INFO: &str = ".trashinfo";

/// The longest name, in bytes, that Linux filesystems take.
pub(crate) const NAME_MAX: usize = 255;

/// Which trash an item goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// The directory with `files` and `info`.
    pub(crate) directory: PathBuf,
    /// The top of the volume, for a trash there. Its info files hold paths from there.
    top: Option<PathBuf>,
}

/// A trash whose directories are open.
#[derive(Debug)]
pub(crate) struct Trash {
    pub(crate) files: OwnedFd,
    pub(crate) info: OwnedFd,
}

/// Says which trash an item goes to, without creating it. `data_home` is `$XDG_DATA_HOME`.
///
/// It refuses here what the move could not do, so that the preview says it and nothing is created.
pub(crate) fn choose(mounts: &Mounts, data_home: &Path, item: &Path) -> Checked<Place> {
    let (top, mount) = top_of(mounts, item)?;
    let (parent, name) = open_parent(mounts, item)?;
    let around = Identity::of_open(&parent)
        .map_err(|error| format!("The folder around it cannot be read: {error}."))?;
    can_move(&parent, name)?;
    // The data home may be reached through a link that the user made.
    let data_home = resolved(data_home);
    let place = if mounts.of(&data_home).is_some_and(|home| home.id == mount) {
        let place = Place {
            directory: data_home.join("Trash"),
            top: None,
        };
        usable(mounts, &place.directory, &around)?;
        place
    } else {
        on_volume(mounts, &top, &around)?
    };
    if place.directory.starts_with(item) {
        return Err("The trash that it would go to is inside of it.".to_owned());
    }
    Ok(place)
}

/// The trash at the top of a volume: the user's folder in a shared `.Trash`, or else a folder of the
/// user's own.
fn on_volume(mounts: &Mounts, top: &Path, around: &Identity) -> Checked<Place> {
    let user = rustix::process::geteuid().as_raw();
    let place = |directory| Place {
        directory,
        top: Some(top.to_path_buf()),
    };
    let shared = top.join(".Trash");
    if is_shared_trash(mounts, &shared) {
        let directory = shared.join(user.to_string());
        if usable(mounts, &directory, around).is_ok() {
            return Ok(place(directory));
        }
    }
    let directory = top.join(format!(".Trash-{user}"));
    usable(mounts, &directory, around)?;
    Ok(place(directory))
}

/// Whether this is a `.Trash` for all users: a real folder with the sticky bit, which keeps them from
/// removing what is not theirs.
fn is_shared_trash(mounts: &Mounts, path: &Path) -> bool {
    open_directory(mounts, path)
        .and_then(Identity::of_open)
        .is_ok_and(|found| found.mode & 0o1000 != 0)
}

/// Whether an item can be moved out of its folder.
fn can_move(parent: &OwnedFd, name: &OsStr) -> Checked<()> {
    if !can_write(parent, OsStr::new(".")) {
        return Err("You cannot change the folder around it, so it cannot be moved.".to_owned());
    }
    let found =
        Identity::of(parent, name).map_err(|error| format!("It cannot be read: {error}."))?;
    if found.is_directory() && !can_write(parent, name) {
        return Err(
            "It is a read-only folder, which cannot be moved to the trash. Give yourself write \
             permission on it first."
                .to_owned(),
        );
    }
    Ok(())
}

/// Whether the system lets this user write there.
pub(crate) fn can_write(directory: &OwnedFd, name: &OsStr) -> bool {
    let wanted = Access::WRITE_OK | Access::EXEC_OK;
    rustix::fs::accessat(directory, name, wanted, AtFlags::EACCESS).is_ok()
}

/// Whether a trash can take an item from a folder, or can be created so that it can. Creates nothing.
fn usable(mounts: &Mounts, trash: &Path, around: &Identity) -> Checked<()> {
    for directory in [trash.to_path_buf(), trash.join("files"), trash.join("info")] {
        match open_directory(mounts, &directory) {
            Ok(open) => check_own(&open, &directory, around)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                check_can_create(mounts, trash, &directory, around)?;
            }
            Err(error) => return Err(cannot_open(&directory, &error)),
        }
    }
    Ok(())
}

/// Only the user's own trash: somebody else could read what lands in it, or swap it.
fn check_own(open: &OwnedFd, path: &Path, around: &Identity) -> Checked<()> {
    let shown = path.display();
    let found = Identity::of_open(open)
        .map_err(|error| format!("The trash at {shown} cannot be read: {error}."))?;
    if found.owner != rustix::process::geteuid().as_raw() {
        return Err(format!("The trash at {shown} belongs to another user."));
    }
    if check_parent(open, &found).is_err() {
        return Err(format!(
            "Others can write to the trash at {shown}. Take that permission away from them first."
        ));
    }
    if !can_write(open, OsStr::new(".")) {
        return Err(format!("You cannot write to the trash at {shown}."));
    }
    check_same_volume(&found, path, around)
}

/// `rename` does not work across mounts, nor from one `Btrfs` subvolume to another.
fn check_same_volume(found: &Identity, path: &Path, around: &Identity) -> Checked<()> {
    if found.mount == around.mount && found.device == around.device {
        Ok(())
    } else {
        Err(format!(
            "It cannot be moved to the trash at {}, which is on another volume or Btrfs subvolume. \
             ReclaimFS never copies to another one.",
            path.display()
        ))
    }
}

/// Whether a missing folder of a trash can be created: the nearest folder above it decides.
fn check_can_create(
    mounts: &Mounts,
    trash: &Path,
    missing: &Path,
    around: &Identity,
) -> Checked<()> {
    for above in missing.ancestors().skip(1) {
        let open = match open_directory(mounts, above) {
            Ok(open) => open,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(cannot_open(above, &error)),
        };
        let found = Identity::of_open(&open).map_err(|error| cannot_open(above, &error))?;
        if !can_write(&open, OsStr::new(".")) {
            return Err(format!(
                "The trash cannot be created, because you cannot write to {}. An administrator can \
                 create the folder {} and give it to you.",
                above.display(),
                trash.display()
            ));
        }
        return check_same_volume(&found, above, around);
    }
    Err("No folder for its trash can be reached.".to_owned())
}

fn cannot_open(path: &Path, error: &io::Error) -> String {
    let shown = path.display();
    let code = error.raw_os_error();
    if code == Some(Errno::LOOP.raw_os_error()) || code == Some(Errno::NOTDIR.raw_os_error()) {
        format!("The trash cannot be used: {shown} is a link or a file, not a folder.")
    } else {
        format!("The trash cannot be used: {shown} cannot be opened: {error}.")
    }
}

/// The path with the links resolved in the part of it that exists.
fn resolved(path: &Path) -> PathBuf {
    for above in path.ancestors() {
        if let Ok(real) = std::fs::canonicalize(above) {
            return match path.strip_prefix(above) {
                Ok(rest) if !rest.as_os_str().is_empty() => real.join(rest),
                _ => real,
            };
        }
    }
    path.to_path_buf()
}

/// Opens a trash, creates what is missing of it, and checks it again.
pub(crate) fn open(mounts: &Mounts, place: &Place) -> Checked<Trash> {
    let shown = place.directory.display();
    let failed = |error: io::Error| format!("The trash at {shown} cannot be used: {error}.");
    let (parent_path, name) = crate::split(&place.directory)?;
    let parent = if place.top.is_none() {
        open_or_create_all(mounts, parent_path)
    } else {
        open_directory(mounts, parent_path)
    }
    .map_err(failed)?;
    let around = Identity::of_open(&parent).map_err(failed)?;
    // A shared `.Trash` can have changed since the preview.
    if place.top.is_some()
        && parent_path.file_name() == Some(OsStr::new(".Trash"))
        && !is_shared_trash(mounts, parent_path)
    {
        return Err(format!("The trash at {shown} is not protected any more."));
    }
    let own = |parent: &OwnedFd, name: &str, path: &Path| -> Checked<OwnedFd> {
        let open = open_or_create(parent, OsStr::new(name)).map_err(failed)?;
        check_own(&open, path, &around)?;
        Ok(open)
    };
    let trash = open_or_create(&parent, name).map_err(failed)?;
    check_own(&trash, &place.directory, &around)?;
    Ok(Trash {
        files: own(&trash, "files", &place.directory.join("files"))?,
        info: own(&trash, "info", &place.directory.join("info"))?,
    })
}

/// Why a move was refused without anything being changed, if it was that.
pub(crate) fn why_not_moved(error: &io::Error) -> Option<&'static str> {
    let code = error.raw_os_error()?;
    if code == Errno::INVAL.raw_os_error() {
        Some("Its volume cannot move something without the risk of replacing something else.")
    } else if code == Errno::XDEV.raw_os_error() {
        Some(
            "It would have to be copied to another volume or Btrfs subvolume, which is never done.",
        )
    } else {
        None
    }
}

/// The same for a whole path. A new account has no `~/.local/share` yet, for example.
fn open_or_create_all(mounts: &Mounts, path: &Path) -> io::Result<OwnedFd> {
    match (
        open_directory(mounts, path),
        path.parent(),
        path.file_name(),
    ) {
        (Err(error), Some(above), Some(name)) if error.kind() == io::ErrorKind::NotFound => {
            open_or_create(&open_or_create_all(mounts, above)?, name)
        }
        (opened, ..) => opened,
    }
}

fn open_or_create(parent: &OwnedFd, name: &OsStr) -> io::Result<OwnedFd> {
    match open_in(parent, name, OFlags::DIRECTORY) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            act::create_directory(parent, name)?;
            act::sync(parent)?;
            open_in(parent, name, OFlags::DIRECTORY)
        }
        opened => opened,
    }
}

impl Place {
    /// Where an item with this name is in the trash.
    pub(crate) fn path_of(&self, name: &OsStr) -> PathBuf {
        self.directory.join("files").join(name)
    }

    /// The contents of the info file: where the item was, and when it was removed, in local time.
    pub(crate) fn info_text(&self, path: &Path, now: jiff::Timestamp) -> Checked<Vec<u8>> {
        let path = match &self.top {
            Some(top) => path
                .strip_prefix(top)
                .map_err(|_| "It is not on the volume of its trash.")?,
            None => path,
        };
        let local = now.to_zoned_datetime(jiff::tz::TimeZone::system());
        let text = format!(
            "[Trash Info]\nPath={}\nDeletionDate={}\n",
            encode(path),
            local.strftime("%Y-%m-%dT%H:%M:%S"),
        );
        Ok(text.into_bytes())
    }
}

/// The name of the info file of an item.
pub(crate) fn info_name(name: &OsStr) -> OsString {
    let mut info = name.to_owned();
    info.push(INFO);
    info
}

/// The names to try for an item in the trash: its own, then with a number. A name that is too long for
/// its info file is cut. The info file keeps the whole old path.
pub(crate) fn names(name: &OsStr) -> impl Iterator<Item = OsString> {
    let name = name.to_owned();
    (1_u32..).map(move |number| {
        let end = if number == 1 {
            String::new()
        } else {
            format!(".{number}")
        };
        with_end(&name, &end, NAME_MAX - INFO.len())
    })
}

/// The name with something after it, cut before that so that both fit into `max` bytes.
pub(crate) fn with_end(name: &OsStr, end: &str, max: usize) -> OsString {
    let bytes = name.as_bytes();
    let mut keep = bytes.len().min(max.saturating_sub(end.len()));
    // Not in the middle of a character. In UTF-8, one has at most three bytes after its first.
    for _ in 0..3 {
        if bytes.get(keep).is_some_and(|byte| byte & 0xc0 == 0x80) {
            keep = keep.saturating_sub(1);
        }
    }
    let mut cut = OsStr::from_bytes(&bytes[..keep]).to_owned();
    cut.push(end);
    cut
}

/// Writes every byte of a path that is not a plain character as `%` and two digits.
fn encode(path: &Path) -> String {
    let mut text = String::new();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()/".contains(&byte) {
            text.push(char::from(byte));
        } else {
            let _ = write!(text, "%{byte:02X}");
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use std::ffi::{OsStr, OsString};
    use std::fs;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::os::unix::fs::{MetadataExt, symlink};
    use std::path::Path;
    use std::process::Command;

    use reclaimfs_core::store::journal::ItemState;

    use super::*;
    use crate::run::Step;
    use crate::testing::{MODULES, MORE_MODULES, World, point_at};

    const TRASH: &str = "home/.local/share/Trash";

    fn around(mounts: &Mounts, folder: &Path) -> Identity {
        Identity::of_open(open_directory(mounts, folder).unwrap()).unwrap()
    }

    fn choose_for(world: &World) -> Checked<Place> {
        let mounts = Mounts::read().unwrap();
        choose(
            &mounts,
            &world.path("home/.local/share"),
            &world.path(MODULES),
        )
    }

    #[test]
    fn a_trash_that_cannot_work_is_refused_before_anything_is_created() {
        type Setup = fn(&World);
        let cases: [(&str, Setup, &str); 8] = [
            (
                "a link",
                |world| {
                    fs::create_dir(world.path("elsewhere")).unwrap();
                    symlink(world.path("elsewhere"), world.path(TRASH)).unwrap();
                },
                "a link or a file",
            ),
            (
                "a file",
                |world| world.write(TRASH, b""),
                "a link or a file",
            ),
            (
                "a link inside",
                |world| {
                    fs::create_dir(world.path(TRASH)).unwrap();
                    symlink("..", world.path(TRASH).join("files")).unwrap();
                },
                "a link or a file",
            ),
            (
                "open to others",
                |world| {
                    fs::create_dir(world.path(TRASH)).unwrap();
                    world.set_mode(TRASH, 0o777);
                },
                "Others can write",
            ),
            (
                "not writable",
                |world| {
                    fs::create_dir(world.path(TRASH)).unwrap();
                    world.set_mode(TRASH, 0o500);
                },
                "cannot write to the trash",
            ),
            (
                "cannot be created",
                |world| {
                    world.set_mode("home/.local/share", 0o500);
                },
                "cannot be created",
            ),
            (
                "a read-only folder",
                |world| world.set_mode(MODULES, 0o500),
                "read-only folder",
            ),
            (
                "a closed parent",
                |world| world.set_mode("data/web-app", 0o500),
                "folder around it",
            ),
        ];
        for (what, setup, expected) in cases {
            let world = World::new();
            setup(&world);
            let reason = choose_for(&world).unwrap_err();
            for path in ["home/.local/share", MODULES, "data/web-app"] {
                world.set_mode(path, 0o755);
            }
            assert!(reason.contains(expected), "{what}: {reason}");
        }
        let world = World::new();
        assert_eq!(choose_for(&world).unwrap().directory, world.path(TRASH));
        assert!(!world.path(TRASH).exists());
    }

    #[test]
    fn the_trash_of_a_volume_is_in_the_shared_one_only_if_that_is_protected() {
        type Setup = fn(&World);
        let user = rustix::process::geteuid().as_raw();
        let (shared, own) = (format!(".Trash/{user}"), format!(".Trash-{user}"));
        let cases: [(&str, Setup, &str); 4] = [
            ("nothing there", |_| {}, &own),
            (
                "with the sticky bit",
                |world| {
                    fs::create_dir(world.path("top/.Trash")).unwrap();
                    world.set_mode("top/.Trash", 0o1777);
                },
                &shared,
            ),
            (
                "without it",
                |world| {
                    fs::create_dir(world.path("top/.Trash")).unwrap();
                    world.set_mode("top/.Trash", 0o777);
                },
                &own,
            ),
            (
                "a link",
                |world| {
                    fs::create_dir(world.path("sticky")).unwrap();
                    world.set_mode("sticky", 0o1777);
                    symlink(world.path("sticky"), world.path("top/.Trash")).unwrap();
                },
                &own,
            ),
        ];
        let mounts = Mounts::read().unwrap();
        for (what, setup, expected) in cases {
            let world = World::new();
            fs::create_dir(world.path("top")).unwrap();
            setup(&world);
            let around = around(&mounts, &world.path("data"));
            let place = on_volume(&mounts, &world.path("top"), &around).unwrap();
            assert_eq!(place.directory, world.path("top").join(expected), "{what}");
            assert!(!place.directory.exists(), "{what}");

            let trash = open(&mounts, &place).unwrap();
            assert_eq!(
                Identity::of_open(&trash.files).unwrap().mode & 0o7077,
                0,
                "{what}"
            );
            let text = place.info_text(&world.path("top/a b"), jiff::Timestamp::now());
            assert!(
                text.unwrap().starts_with(b"[Trash Info]\nPath=a%20b\n"),
                "{what}"
            );
        }
    }

    #[test]
    fn a_volume_whose_top_cannot_be_written_says_what_helps() {
        let mounts = Mounts::read().unwrap();
        let world = World::new();
        fs::create_dir(world.path("top")).unwrap();
        world.set_mode("top", 0o500);
        let around = around(&mounts, &world.path("data"));
        let reason = on_volume(&mounts, &world.path("top"), &around).unwrap_err();
        world.set_mode("top", 0o755);
        assert!(reason.contains("An administrator can create"), "{reason}");
    }

    #[test]
    fn a_trash_on_another_volume_or_subvolume_is_refused() {
        let mounts = Mounts::read().unwrap();
        let world = World::new();
        let here = around(&mounts, &world.path("data"));
        let elsewhere = [
            Identity {
                mount: here.mount + 1,
                ..here
            },
            Identity {
                device: (here.device.0, here.device.1 + 1),
                ..here
            },
        ];
        for other in elsewhere {
            let reason = usable(&mounts, &world.path(TRASH), &other).unwrap_err();
            assert!(reason.contains("never copies"), "{reason}");
        }
    }

    #[test]
    fn missing_folders_above_the_trash_of_the_home_directory_are_created_with_it() {
        let world = World::new();
        let mounts = Mounts::read().unwrap();
        let data_home = world.path("home/new/share");
        let place = choose(&mounts, &data_home, &world.path(MODULES)).unwrap();
        assert!(!world.path("home/new").exists());

        open(&mounts, &place).unwrap();
        for created in ["home/new", "home/new/share", "home/new/share/Trash/files"] {
            let mode = fs::metadata(world.path(created)).unwrap().mode();
            assert_eq!(mode & 0o777, 0o700, "{created}");
        }
    }

    #[test]
    fn a_trash_that_became_a_link_after_the_preview_is_not_used() {
        let world = World::new();
        let preview = world.preview(&[MODULES]);
        fs::create_dir(world.path("elsewhere")).unwrap();
        symlink(world.path("elsewhere"), world.path(TRASH)).unwrap();
        let report = world.run_with(preview, &|_| {});
        assert_eq!(report.items[0].state, ItemState::Skipped, "{report:?}");
        assert_eq!(fs::read_dir(world.path("elsewhere")).unwrap().count(), 0);
        assert!(world.path(MODULES).exists());
    }

    #[test]
    fn a_name_is_cut_to_leave_room_for_its_info_file_and_between_characters() {
        let long = OsString::from("a".repeat(255));
        let wide = OsString::from("é".repeat(127));
        for name in [&long, &wide, &OsString::from("short")] {
            for new_name in names(name).take(3) {
                assert!(info_name(&new_name).len() <= NAME_MAX, "{new_name:?}");
                assert!(new_name.to_str().is_some(), "{new_name:?}");
            }
        }
        let first: Vec<_> = names(OsStr::new("short")).take(3).collect();
        assert_eq!(first, ["short", "short.2", "short.3"]);
    }

    #[test]
    fn a_path_is_written_byte_by_byte() {
        let cases: [(&[u8], &str); 4] = [
            (b"/data/a b", "/data/a%20b"),
            (b"/data/100%", "/data/100%25"),
            (b"/data/two\nlines", "/data/two%0Alines"),
            (b"/data/\xff", "/data/%FF"),
        ];
        for (path, expected) in cases {
            assert_eq!(encode(Path::new(OsStr::from_bytes(path))), expected);
        }
    }

    #[test]
    fn a_refusal_to_move_is_told_apart_from_a_failure() {
        for (code, is_refusal) in [
            (Errno::INVAL, true),
            (Errno::XDEV, true),
            (Errno::ACCESS, false),
        ] {
            let error = io::Error::from(code);
            assert_eq!(why_not_moved(&error).is_some(), is_refusal, "{code:?}");
        }
    }

    #[test]
    fn what_is_left_in_either_half_of_the_trash_is_not_touched() {
        for (left, other) in [
            ("files/node_modules", "info"),
            ("info/node_modules.trashinfo", "files"),
        ] {
            let world = World::new();
            world.write(&format!("{TRASH}/{left}"), b"left");
            let report = world.run(world.preview(&[MODULES]));
            assert_eq!(report.items[0].state, ItemState::Done, "{left}: {report:?}");
            let trash = world.path(TRASH);
            assert_eq!(fs::read(trash.join(left)).unwrap(), b"left");
            assert!(trash.join("files/node_modules.2/b").exists(), "{left}");
            assert!(
                trash.join("info/node_modules.2.trashinfo").exists(),
                "{left}"
            );
            // No info file was left for the name that did not work.
            assert_eq!(
                fs::read_dir(trash.join(other)).unwrap().count(),
                1,
                "{left}"
            );
        }
    }

    #[test]
    fn a_move_that_fails_leaves_no_info_file() {
        let world = World::new();
        let report = world.run_with(world.preview(&[MODULES]), &|step| {
            if step == Step::InfoWritten {
                world.set_mode("data/web-app", 0o500);
            }
        });
        world.set_mode("data/web-app", 0o755);
        assert_eq!(report.items[0].state, ItemState::Failed, "{report:?}");
        assert!(world.path(MODULES).exists());
        assert_eq!(
            fs::read_dir(world.path(TRASH).join("info"))
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn something_swapped_in_at_the_last_moment_goes_back_only_if_the_old_name_is_free() {
        for is_taken_again in [false, true] {
            let world = World::new();
            let preview = world.preview(&[MODULES, MORE_MODULES]);
            let report = world.run_with(preview, &|step| match step {
                Step::InfoWritten => {
                    world.rename(MODULES, "data/web-app/old");
                    world.write(&format!("{MODULES}/other"), b"other");
                }
                Step::Moved if is_taken_again => world.write(MODULES, b"newer"),
                _ => {}
            });
            assert!(report.stopped.is_some(), "{report:?}");
            let states: Vec<_> = report.items.iter().map(|item| item.state).collect();
            assert_eq!(
                states,
                [ItemState::Failed, ItemState::Skipped],
                "{report:?}"
            );
            let trashed = world.path(TRASH).join("files/node_modules");
            let info = world.path(TRASH).join("info/node_modules.trashinfo");
            if is_taken_again {
                assert_eq!(fs::read(world.path(MODULES)).unwrap(), b"newer");
                assert!(trashed.join("other").exists() && info.exists());
                let detail = report.items[0].detail.as_deref().unwrap();
                assert!(detail.contains(trashed.to_str().unwrap()), "{detail}");
            } else {
                assert!(world.path(MODULES).join("other").exists());
                assert!(!trashed.exists() && !info.exists());
            }
        }
    }

    /// Names that are hard to write into an info file, each moved to the trash.
    fn move_odd_names(world: &World) -> Vec<PathBuf> {
        let long = "x".repeat(255);
        let names: [&[u8]; 5] = [
            b"a b (1)!",
            b"100% #?",
            b"two\nlines",
            b"latin-\xe9",
            long.as_bytes(),
        ];
        let mut moved = Vec::new();
        for name in names {
            let path = world.path("data").join(OsString::from_vec(name.to_vec()));
            fs::File::create_new(&path).unwrap();
            let mut preview = world.preview(&[MODULES]);
            point_at(&mut preview, &path);
            let report = world.run_with(preview, &|_| {});
            assert_eq!(report.items[0].state, ItemState::Done, "{report:?}");
            moved.push(path);
        }
        moved
    }

    #[test]
    fn odd_and_very_long_names_go_to_the_trash_and_come_back() {
        let world = World::new();
        let moved = move_odd_names(&world);
        let ids: Vec<_> = world
            .journal()
            .journal()
            .unwrap()
            .iter()
            .map(|item| item.id)
            .collect();
        let preview = world.cleaner.preview_restore(&ids, false, false).unwrap();
        let report = world.run(preview);
        assert_eq!(report.items.len(), moved.len(), "{report:?}");
        assert!(moved.iter().all(|path| path.exists()), "{report:?}");
    }

    /// The exit criterion: the desktop's own tool lists what was moved, with the right old place.
    #[test]
    fn gio_lists_what_is_in_the_trash() {
        let (gio, bus) = (
            Path::new("/usr/bin/gio"),
            Path::new("/usr/bin/dbus-run-session"),
        );
        // gio asks a service of gvfs for the trash. Debian, Fedora and Arch keep it in different places.
        let service = ["/usr/lib/gvfs", "/usr/libexec", "/usr/lib"]
            .iter()
            .any(|folder| Path::new(folder).join("gvfsd-trash").exists());
        if !gio.exists() || !bus.exists() || !service {
            // CI installs all three, so that this cannot go unnoticed there.
            assert!(std::env::var_os("CI").is_none(), "gio cannot list a trash");
            #[expect(clippy::print_stderr, reason = "says why the test did nothing")]
            {
                eprintln!("skipped: gio, dbus-run-session or gvfs is missing");
            }
            return;
        }
        let world = World::new();
        let moved = move_odd_names(&world);
        let runtime = world.path("run");
        fs::create_dir(&runtime).unwrap();
        world.set_mode("run", 0o700);
        // A bus of its own: the one of the session would show the real trash of this user.
        let listed = Command::new(bus)
            .args([
                "--".as_ref(),
                gio.as_os_str(),
                "trash".as_ref(),
                "--list".as_ref(),
            ])
            .env_clear()
            .env("HOME", world.path("home"))
            .env("XDG_DATA_HOME", world.path("home/.local/share"))
            .env("XDG_RUNTIME_DIR", &runtime)
            .env("GVFS_DISABLE_FUSE", "1")
            .env("LANG", "C.UTF-8")
            .output()
            .unwrap();
        assert!(
            listed.status.success(),
            "{}",
            String::from_utf8_lossy(&listed.stderr)
        );
        // The list can name other trashes of the computer, so it is never printed.
        for path in moved {
            // gio leaves a name that is not UTF-8 out of its list, also one that it moved itself.
            if path.to_str().is_none() {
                continue;
            }
            let mut wanted = vec![b'\t'];
            wanted.extend_from_slice(path.as_os_str().as_bytes());
            wanted.push(b'\n');
            let found = listed
                .stdout
                .windows(wanted.len())
                .any(|part| part == wanted);
            assert!(found, "not listed: {path:?}");
        }
        assert_eq!(world.path(TRASH).metadata().unwrap().mode() & 0o077, 0);
    }
}
