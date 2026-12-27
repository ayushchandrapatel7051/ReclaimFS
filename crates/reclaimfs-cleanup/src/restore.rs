//! Puts items from the trash back to where they were. Nothing is ever replaced (S8).

use std::cell::RefCell;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use reclaimfs_core::detect::{Reclaimable, Restoration, Risk};
use reclaimfs_core::plan::LeftOut;
use reclaimfs_core::scan::CancelToken;
use reclaimfs_core::store::Store;
use reclaimfs_core::store::journal::{Action, Item, ItemId, ItemState, NewItem};
use rustix::fs::OFlags;

use crate::checks::{check_parent, hold};
use crate::fingerprint::Fingerprint;
use crate::handles::{Identity, Mounts, open_directory, open_in, open_parent};
use crate::history::{Left, left};
use crate::preview::{Prepared, Preview, PreviewItem, Way};
use crate::purge::Known;
use crate::run::{Miss, Step, Tools, after_restore, check, failed, journal_start};
use crate::{Checked, Cleaner, CleanupError, act, purge, trash};

pub(crate) fn preview(
    cleaner: &Cleaner,
    ids: &[ItemId],
    beside: bool,
    create_folders: bool,
) -> Result<Preview, CleanupError> {
    // Places that an earlier item of this preview goes to, which are still free on the disk.
    let claimed = RefCell::new(HashSet::new());
    of_trashed(cleaner, ids, Action::Restore, |item| {
        let mounts = Mounts::read().map_err(|error| error.to_string())?;
        let trashed = item
            .trash_path
            .as_deref()
            .ok_or("It is not in the trash.")?;
        let (files, trash_name) = open_parent(&mounts, trashed)?;
        let found = Identity::of(&files, trash_name)
            .map_err(|error| format!("It cannot be read: {error}."))?;
        if found.is_directory() && !trash::can_write(&files, trash_name) {
            return Err("It is a read-only folder now, which cannot be moved.".to_owned());
        }
        let from = Identity::of_open(&files).map_err(|error| format!("{error}."))?;
        let (directory, name) = crate::split(&item.entry.path)?;
        let (open, missing) = reach(&mounts, directory, &from)?;
        if !missing.is_empty() && !create_folders {
            return Err(gone(directory));
        }
        let is_free = |name: &OsStr| {
            !claimed.borrow().contains(&directory.join(name))
                && (!missing.is_empty()
                    || Identity::of(&open, name)
                        .is_err_and(|error| error.kind() == io::ErrorKind::NotFound))
        };
        let name = if is_free(name) {
            name.to_owned()
        } else if beside {
            names_beside(name)
                .find(|name| is_free(name))
                .ok_or("There is no free name next to its old place.")?
        } else {
            return Err(
                "Something else is at its old place now. It can be put back next to it, \
                        under another name."
                    .to_owned(),
            );
        };
        let goes_to = directory.join(&name);
        claimed.borrow_mut().insert(goes_to.clone());
        Ok((
            Way::Restore {
                name,
                create_folders,
            },
            Some(goes_to),
        ))
    })
}

/// `name (restored)`, then `name (restored 2)` and so on.
fn names_beside(name: &OsStr) -> impl Iterator<Item = OsString> {
    (1_u32..1000).map(move |number| {
        let end = if number == 1 {
            " (restored)".to_owned()
        } else {
            format!(" (restored {number})")
        };
        trash::with_end(name, &end, trash::NAME_MAX)
    })
}

fn gone(directory: &Path) -> String {
    format!(
        "The folder it was in, {}, is gone. It can be put back if that folder is created again.",
        directory.display()
    )
}

/// Opens the folder that an item goes back to, or the nearest one above it that is still there, and
/// returns the names of those that are missing, the upper ones first.
///
/// The folder has to pass what every parent passes: it is the user's own and nobody else can write to
/// it. That rules out system folders. What became protected since is no reason to refuse: it is where
/// the user had it, and putting back replaces nothing.
fn reach<'a>(
    mounts: &Mounts,
    directory: &'a Path,
    from: &Identity,
) -> Checked<(OwnedFd, Vec<&'a OsStr>)> {
    let mut there = directory;
    let mut missing = Vec::new();
    let open = loop {
        match open_directory(mounts, there) {
            Ok(open) => break open,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let (above, name) = crate::split(there)?;
                missing.push(name);
                there = above;
            }
            Err(error) => {
                return Err(format!("Its old place cannot be reached safely: {error}."));
            }
        }
    };
    missing.reverse();
    let found = Identity::of_open(&open)
        .map_err(|error| format!("The folder around it cannot be read: {error}."))?;
    if found.mount != from.mount || found.device != from.device {
        return Err("Its old place is on another volume than its trash now.".to_owned());
    }
    check_parent(&open, &found)?;
    if !trash::can_write(&open, OsStr::new(".")) {
        return Err(format!("You cannot write to {}.", there.display()));
    }
    Ok((open, missing))
}

/// Creates the missing folders, each one inside of the one before.
fn create_below(mut directory: OwnedFd, missing: &[&OsStr]) -> io::Result<OwnedFd> {
    for name in missing {
        act::create_directory(&directory, name)?;
        act::sync(&directory)?;
        directory = open_in(&directory, name, OFlags::DIRECTORY)?;
    }
    Ok(directory)
}

/// A preview of items that are in the trash. `way` says what to do with each, and where it goes.
pub(crate) fn of_trashed(
    cleaner: &Cleaner,
    ids: &[ItemId],
    action: Action,
    way: impl Fn(&Item) -> Checked<(Way, Option<PathBuf>)>,
) -> Result<Preview, CleanupError> {
    let journal = cleaner.journal()?;
    let mounts = Mounts::read()?;
    let mut items = Vec::new();
    let mut left_out = Vec::new();
    // An interrupted removal has to be resolved first. While another cleanup runs, this does nothing.
    let _ = cleaner.recover();
    let mut seen = HashSet::new();
    for &id in ids.iter().filter(|&&id| seen.insert(id)) {
        let Some(item) = journal.journal_item(id)? else {
            // It has no path, and it must not vanish from the answer.
            left_out.push(LeftOut {
                path: PathBuf::new(),
                allocated_bytes: 0,
                reasons: vec![format!("The journal has no item with the number {}.", id.0)],
            });
            continue;
        };
        let later = journal.journal_items_from(id)?;
        let prepare = || -> Checked<Prepared> {
            let (source, identity, fingerprint) = find_in_trash(&mounts, &journal, &item, &later)?;
            let (way, goes_to) = way(&item)?;
            // For a restore, the journal holds where it goes, so that it is found there after a crash.
            let path = goes_to.clone().unwrap_or_else(|| item.entry.path.clone());
            Ok(Prepared {
                shown: PreviewItem {
                    item: Some(id),
                    path: item.entry.path.clone(),
                    what: item.entry.what.clone(),
                    goes_to,
                    stays: item.entry.stays.clone(),
                    allocated_bytes: item.entry.allocated_bytes,
                    // A purge counts what is really there, and a restore frees nothing.
                    reclaimable: Reclaimable::AtLeast(0),
                    risk: Risk::Review,
                    reasons: match left(&later) {
                        Left::Partly => {
                            vec![
                                "An earlier removal of it did not finish, so a part may be missing."
                                    .to_owned(),
                            ]
                        }
                        _ => Vec::new(),
                    },
                    evidence: Vec::new(),
                    restoration: Restoration::default(),
                },
                entry: NewItem {
                    origin: Some(id),
                    path,
                    ..item.entry.clone()
                },
                source,
                identity,
                fingerprint,
                way,
            })
        };
        match prepare() {
            Ok(prepared) => items.push(prepared),
            Err(reason) => left_out.push(LeftOut {
                path: item.entry.path.clone(),
                allocated_bytes: item.entry.allocated_bytes,
                reasons: vec![reason],
            }),
        }
    }
    let reclaimable = Reclaimable::total(items.iter().map(|item| item.shown.reclaimable));
    Ok(Preview {
        action,
        made_at: SystemTime::now(),
        made: Instant::now(),
        items,
        left_out,
        reclaimable,
        plan: None,
    })
}

/// Finds an item that `ReclaimFS` moved to the trash, if it is still there and still the same. `later`
/// is what later runs did with it (S7).
///
/// What a removal has left cannot have the recorded fingerprint. It is accepted only if `ReclaimFS`
/// started that removal, its inode is the same, and everything in it was there when the removal began.
pub(crate) fn find_in_trash(
    mounts: &Mounts,
    journal: &Store,
    item: &Item,
    later: &[Item],
) -> Checked<(PathBuf, Identity, Fingerprint)> {
    if item.is_from_elsewhere {
        return Err(crate::ELSEWHERE.to_owned());
    }
    let source = item
        .trash_path
        .clone()
        .filter(|_| item.action == Action::Trash && item.state == ItemState::Done)
        .ok_or("ReclaimFS did not move it to the trash.")?;
    let is_whole = match left(later) {
        Left::Whole => true,
        Left::Partly => false,
        Left::UnderWay => return Err("A removal of it has not ended yet.".to_owned()),
        Left::Restored => return Err("It was put back already.".to_owned()),
        Left::Purged => return Err("It was removed for good already.".to_owned()),
    };
    let held = hold(mounts, &source, &CancelToken::default())
        .map_err(|reason| format!("It is not in the trash any more, or not as it was. {reason}"))?;
    mounts.check_volume(&held.parent, &item.entry.volume_key)?;
    let is_same = held.identity.inode == item.entry.inode
        && (!is_whole || held.fingerprint.lasting == item.entry.fingerprint);
    if !is_same {
        return Err("What is in the trash under its name is not the same any more.".to_owned());
    }
    if !is_whole {
        let known = journal
            .contents(item.id)
            .map_err(|error| format!("The journal cannot be read: {error}."))?
            .and_then(|entries| Known::read(&entries))
            .ok_or(
                "A part of it was removed, and it is not known what was in it before. Look at it in \
                 the trash of your desktop.",
            )?;
        purge::check_known(mounts, &source, &known)?;
    }
    Ok((source, held.identity, held.fingerprint))
}

/// Moves one item back.
pub(crate) fn carry_out(tools: &mut Tools<'_>, id: ItemId, item: &Prepared) -> Result<(), Miss> {
    let Way::Restore {
        name,
        create_folders,
    } = &item.way
    else {
        return Err(Miss::Skipped("It is not to be put back.".to_owned()));
    };
    let held = check(tools, item)?;
    let (_, trashed) = crate::split(&item.source)?;
    let (directory, _) = crate::split(&item.entry.path)?;
    let from = Identity::of_open(&held.parent).map_err(|error| format!("{error}."))?;
    let (open, missing) = reach(&tools.mounts, directory, &from)?;
    if !missing.is_empty() && !*create_folders {
        return Err(Miss::Skipped(gone(directory)));
    }
    let taken = || Miss::Skipped("Something else is at its place now.".to_owned());
    if missing.is_empty() && Identity::of(&open, name).is_ok() {
        return Err(taken());
    }
    journal_start(tools, id, &item.source)?;
    let parent = create_below(open, &missing).map_err(|error| failed(Action::Restore, &error))?;
    act::rename(&held.parent, trashed, &parent, name).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            taken()
        } else if let Some(reason) = trash::why_not_moved(&error) {
            Miss::Skipped(reason.to_owned())
        } else {
            failed(Action::Restore, &error)
        }
    })?;
    (tools.at)(Step::Moved);
    after_restore(tools, &held, &parent, item, name)?;
    if let Some(origin) = item.entry.origin {
        let _ = tools.journal.forget_contents(origin);
    }
    remove_info(tools, item, trashed);
    Ok(())
}

/// The trash must no longer list what is not in it. If that fails, only a line too many is left.
pub(crate) fn remove_info(tools: &Tools<'_>, item: &Prepared, trashed: &OsStr) {
    let Some(directory) = item.source.parent().and_then(|files| files.parent()) else {
        return;
    };
    if let Ok(info) = crate::handles::open_directory(&tools.mounts, &directory.join("info")) {
        let _ = act::remove_file(&info, &trash::info_name(trashed));
        let _ = act::sync(&info);
        (tools.at)(Step::InfoRemoved);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};

    use reclaimfs_core::store::journal::ItemId;

    use super::*;
    use crate::testing::{MODULES, World};

    /// Moves the packages of the first project to the trash.
    fn trashed(world: &World) -> ItemId {
        let report = world.run(world.preview(&[MODULES]));
        assert_eq!(report.items[0].state, ItemState::Done, "{report:?}");
        report.items[0].item
    }

    fn restore(world: &World, id: ItemId, create_folders: bool) -> Preview {
        world
            .cleaner
            .preview_restore(&[id], false, create_folders)
            .unwrap()
    }

    fn reason(preview: &Preview) -> String {
        let shown = preview.describe();
        assert_eq!(shown.items, []);
        shown.left_out[0].reasons.join(" ")
    }

    #[test]
    fn an_item_gets_a_free_name_next_to_a_taken_one() {
        let world = World::new();
        let first = trashed(&world);
        world.write(&format!("{MODULES}/b/package.json"), b"{}");
        world.write(
            &format!("{MODULES}/.package-lock.json"),
            br#"{"packages": {"node_modules/b": {}}}"#,
        );
        let second = trashed(&world);
        world.write(MODULES, b"taken");
        assert!(reason(&restore(&world, first, false)).contains("next to it"));

        // The same id twice is one item, and two items never get the same name.
        let preview = world
            .cleaner
            .preview_restore(&[first, first, second], true, false)
            .unwrap();
        let goes_to: Vec<_> = preview
            .describe()
            .items
            .into_iter()
            .map(|item| item.goes_to)
            .collect();
        let beside = |end| Some(world.path(&format!("{MODULES} {end}")));
        assert_eq!(goes_to, [beside("(restored)"), beside("(restored 2)")]);
        let report = world.run(preview);
        assert!(
            report
                .items
                .iter()
                .all(|item| item.state == ItemState::Done),
            "{report:?}"
        );
        assert_eq!(fs::read(world.path(MODULES)).unwrap(), b"taken");
        assert!(
            world
                .path(&format!("{MODULES} (restored)/b/index.js"))
                .exists()
        );
        // The journal says where each one went.
        let journal = world.journal().journal().unwrap();
        assert_eq!(
            journal.last().unwrap().entry.path,
            beside("(restored 2)").unwrap()
        );
    }

    #[test]
    fn folders_that_are_gone_are_created_only_if_asked() {
        let world = World::new();
        let before = world.tree(MODULES);
        let id = trashed(&world);
        world.rename("data", "moved");
        assert!(reason(&restore(&world, id, false)).contains("is gone"));
        assert!(!world.path("data").exists());

        let report = world.run(restore(&world, id, true));
        assert_eq!(report.items[0].state, ItemState::Done, "{report:?}");
        assert_eq!(world.tree(MODULES), before);
        for folder in ["data", "data/web-app"] {
            let mode = world.path(folder).metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{folder}");
        }
    }

    #[test]
    fn a_folder_that_goes_after_the_preview_is_not_created() {
        let world = World::new();
        let id = trashed(&world);
        let preview = restore(&world, id, false);
        world.rename("data/web-app", "moved");
        let report = world.run(preview);
        assert_eq!(report.items[0].state, ItemState::Skipped, "{report:?}");
        assert!(!world.path("data/web-app").exists());
    }

    #[test]
    fn nothing_is_put_back_through_a_link_or_into_a_shared_folder() {
        type Setup = fn(&World);
        let cases: [(&str, Setup); 3] = [
            ("a link on the way", |world| {
                world.rename("data/web-app", "data/moved");
                symlink("moved", world.path("data/web-app")).unwrap();
            }),
            ("others can change the folder", |world| {
                world.set_mode("data/web-app", 0o777);
            }),
            (
                "others can change the folder above a missing one",
                |world| {
                    world.rename("data/web-app", "moved");
                    world.set_mode("data", 0o777);
                },
            ),
        ];
        for (what, setup) in cases {
            let world = World::new();
            let id = trashed(&world);
            setup(&world);
            assert_ne!(reason(&restore(&world, id, true)), "", "{what}");
            assert!(!world.path(MODULES).exists(), "{what}");
        }
    }

    #[test]
    fn something_swapped_into_the_trash_at_the_last_moment_stays_there() {
        let world = World::new();
        let id = trashed(&world);
        let in_trash = "home/.local/share/Trash/files/node_modules";
        let report = world.run_with(restore(&world, id, false), &|step| {
            if step == Step::Journaled {
                world.rename(in_trash, "kept");
                world.write(&format!("{in_trash}/other"), b"other");
            }
        });
        assert_eq!(report.items[0].state, ItemState::Failed, "{report:?}");
        assert!(report.stopped.is_some());
        assert!(!world.path(MODULES).exists());
        assert_eq!(
            fs::read(world.path(in_trash).join("other")).unwrap(),
            b"other"
        );
        let info = "home/.local/share/Trash/info/node_modules.trashinfo";
        assert!(world.path(info).exists());
    }

    #[test]
    fn nothing_is_put_back_onto_another_volume() {
        let world = World::new();
        let mounts = Mounts::read().unwrap();
        let folder = world.path("data");
        let here = Identity::of_open(open_directory(&mounts, &folder).unwrap()).unwrap();
        let elsewhere = Identity {
            mount: here.mount + 1,
            ..here
        };
        let refused = reach(&mounts, &folder, &elsewhere).unwrap_err();
        assert!(refused.contains("another volume"), "{refused}");
    }
}
