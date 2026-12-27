//! One test or more for each rule S1 to S12 in `docs/SAFETY.md`. The name of a test starts with the rule.

#![expect(
    clippy::disallowed_methods,
    reason = "the tests change files that they created"
)]

mod elsewhere;

use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use reclaimfs_core::detect::Reclaimable;
use reclaimfs_core::plan::Choice;
use reclaimfs_core::scan::CancelToken;
use reclaimfs_core::store::journal::{Action, ItemId, ItemState, NewItem};

use crate::checks::hold;
use crate::handles::{Mounts, volume_key};
use crate::run::Step;
use crate::testing::{MODULES, MORE_MODULES, World, point_at};
use crate::{ApprovalError, CleanupError, Whereabouts, check_user};

fn states(report: &crate::RunReport) -> Vec<ItemState> {
    report.items.iter().map(|item| item.state).collect()
}

#[test]
fn s1_only_one_module_of_this_crate_may_change_files() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut exempt = Vec::new();
    let mut waiting = vec![source.clone()];
    while let Some(directory) = waiting.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                waiting.push(path);
            } else if fs::read_to_string(&path)
                .unwrap()
                .contains("disallowed_methods")
            {
                let inside = path.strip_prefix(&source).unwrap();
                exempt.push(inside.to_str().unwrap().to_owned());
            }
        }
    }
    // Opens files only to read them, and the tests.
    exempt.retain(|name| {
        !["handles.rs", "testing.rs"].contains(&name.as_str())
            && !name.ends_with("tests.rs")
            && !name.contains("tests/")
    });
    assert_eq!(exempt, ["act.rs"]);
}

#[test]
fn s2_only_the_preview_that_was_shown_can_be_approved() {
    let world = World::new();
    let (first, second) = (world.preview(&[MODULES]), world.preview(&[MORE_MODULES]));
    let code = first.describe().code;
    assert_ne!(code, second.describe().code);
    assert_eq!(
        second.approve(&code).unwrap_err(),
        ApprovalError::OtherPreview
    );
    first.approve(&code).unwrap();
    assert!(world.path(MODULES).exists() && world.path(MORE_MODULES).exists());
}

#[test]
fn s2_an_approval_ends_after_fifteen_minutes_and_when_the_clock_is_set_back() {
    let world = World::new();
    let approve = |change: fn(SystemTime) -> SystemTime| {
        let preview = world.preview(&[MODULES]);
        let code = preview.describe().code;
        let now = change(preview.made_at);
        preview.approve_at(&code, now).map(drop)
    };
    assert_eq!(approve(|made| made + Duration::from_mins(14)), Ok(()));
    assert_eq!(
        approve(|made| made + Duration::from_mins(16)),
        Err(ApprovalError::Expired)
    );
    assert_eq!(
        approve(|made| made - Duration::from_secs(1)),
        Err(ApprovalError::Expired)
    );
}

#[test]
fn s3_what_is_protected_never_gets_into_a_plan() {
    let world = World::new();
    let git = |arguments: &[&str]| {
        let done = Command::new("git")
            .current_dir(world.path("data/web-app"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .args(arguments)
            .status()
            .unwrap();
        assert!(done.success());
    };
    // Nothing is committed yet.
    git(&["init", "-q"]);
    let plan = world.plan(&[MODULES, MORE_MODULES, "data/web-app/src"]);
    let paths: Vec<_> = plan.items().iter().map(|item| item.path.clone()).collect();
    assert_eq!(paths, [world.path(MORE_MODULES)]);
    assert_eq!(plan.left_out().len(), 2);
    assert!(plan.left_out().iter().all(|left| !left.reasons.is_empty()));
}

#[test]
fn s3_what_became_protected_after_the_preview_is_skipped() {
    let world = World::new();
    let preview = world.preview(&[MODULES]);
    let done = Command::new("git")
        .args(["init", "-q"])
        .current_dir(world.path("data/web-app"))
        .status()
        .unwrap();
    assert!(done.success());
    let report = world.run(preview);
    assert_eq!(states(&report), [ItemState::Skipped], "{report:?}");
    assert!(world.path(MODULES).exists());
}

#[test]
fn s4_an_item_that_cannot_be_checked_is_left_out_with_the_reason() {
    let world = World::new();
    let closed = world.path(MODULES).join("b");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    let preview = world.preview(&[MODULES, MORE_MODULES]).describe();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(preview.items.len(), 1);
    assert_eq!(preview.items[0].path, world.path(MORE_MODULES));
    assert_eq!(preview.left_out.len(), 1);
    assert_ne!(preview.left_out[0].reasons[0], "");
}

/// What happens to an item after the preview, with a name.
type Change = (&'static str, fn(&Path));

#[test]
fn s5_skips_item_changed_since_preview() {
    let changes: [Change; 5] = [
        ("a new file deep inside", |item| {
            fs::write(item.join("b/new.js"), "1").unwrap();
        }),
        (
            "a file with other content of the same length and date",
            |item| {
                let file = item.join("b/index.js");
                let before = fs::metadata(&file).unwrap();
                fs::write(&file, "1".repeat(20_000)).unwrap();
                let file = fs::File::options().write(true).open(&file).unwrap();
                file.set_modified(before.modified().unwrap()).unwrap();
            },
        ),
        ("a file that is gone", |item| {
            fs::remove_file(item.join("b/package.json")).unwrap();
        }),
        ("another directory under the same name", |item| {
            fs::rename(item, item.with_file_name("old")).unwrap();
            fs::create_dir(item).unwrap();
        }),
        ("a symlink in its place", |item| {
            fs::rename(item, item.with_file_name("old")).unwrap();
            symlink("old", item).unwrap();
        }),
    ];
    for (what, change) in changes {
        let world = World::new();
        let preview = world.preview(&[MODULES, MORE_MODULES]);
        change(&world.path(MODULES));
        let report = world.run_with(preview, &|_| {});
        for item in &report.items {
            let is_changed = item.path == world.path(MODULES);
            let expected = if is_changed {
                ItemState::Skipped
            } else {
                ItemState::Done
            };
            assert_eq!(item.state, expected, "{what}: {report:?}");
        }
        assert!(fs::symlink_metadata(world.path(MODULES)).is_ok(), "{what}");
    }
}

#[test]
fn s6_a_directory_on_the_way_that_became_a_symlink_leads_nowhere() {
    let world = World::new();
    let preview = world.preview(&[MODULES]);
    // The same directory under another name, with a symlink in its old place.
    fs::rename(world.path("data/web-app"), world.path("data/moved")).unwrap();
    symlink("moved", world.path("data/web-app")).unwrap();
    assert!(world.path(MODULES).exists());
    let report = world.run_with(preview, &|_| {});
    assert_eq!(states(&report), [ItemState::Skipped], "{report:?}");
    assert!(world.path("data/moved/node_modules/b").exists());
}

#[test]
fn s7_items_go_to_the_trash_and_a_purge_needs_its_own_approval() {
    let world = World::new();
    let preview = world.preview(&[MODULES]);
    let trash_code = preview.describe().code;
    let report = world.run(preview);
    assert_eq!(states(&report), [ItemState::Done], "{report:?}");
    assert!(!world.path(MODULES).exists());
    let trash = world.path("home/.local/share/Trash");
    assert!(trash.join("files/node_modules/b/index.js").exists());
    let info = fs::read_to_string(trash.join("info/node_modules.trashinfo")).unwrap();
    assert!(info.starts_with("[Trash Info]\nPath=/"), "{info}");

    let purge = world
        .cleaner
        .preview_purge(&[report.items[0].item])
        .unwrap();
    assert_eq!(purge.describe().items.len(), 1);
    assert_eq!(
        purge.approve(&trash_code).unwrap_err(),
        ApprovalError::OtherPreview
    );
    let purge = world
        .cleaner
        .preview_purge(&[report.items[0].item])
        .unwrap();
    let report = world.run(purge);
    assert_eq!(states(&report), [ItemState::Done], "{report:?}");
    assert!(!trash.join("files/node_modules").exists());
    assert!(!trash.join("info/node_modules.trashinfo").exists());
}

#[test]
fn s7_nothing_else_in_the_trash_can_be_purged() {
    let world = World::new();
    let id = world.run(world.preview(&[MODULES])).items[0].item;
    let files = world.path("home/.local/share/Trash/files");
    world.write("home/.local/share/Trash/files/holiday.jpg", b"0");
    // Somebody put something else in place of the item.
    fs::rename(files.join("node_modules"), files.join("other")).unwrap();
    world.write(
        "home/.local/share/Trash/files/node_modules/letter.txt",
        b"0",
    );
    for item in [id, ItemId(id.0 + 1)] {
        let preview = world.cleaner.preview_purge(&[item]).unwrap().describe();
        assert_eq!(preview.items, [], "{preview:?}");
    }
}

#[test]
fn s8_nothing_is_overwritten_in_the_trash_or_by_a_restore() {
    let world = World::new();
    let before = world.tree(MODULES);
    // Both items have the same name, and so has something that was there before.
    world.write("home/.local/share/Trash/files/node_modules", b"mine");
    let report = world.run(world.preview(&[MODULES, MORE_MODULES]));
    assert_eq!(states(&report), [ItemState::Done; 2], "{report:?}");
    let files = world.path("home/.local/share/Trash/files");
    assert_eq!(fs::read(files.join("node_modules")).unwrap(), b"mine");
    assert_eq!(fs::read_dir(&files).unwrap().count(), 3);

    let first = report
        .items
        .iter()
        .find(|item| item.path == world.path(MODULES));
    let id = first.unwrap().item;
    // The name is taken again.
    world.write(&format!("{MODULES}/new.js"), b"new");
    let preview = world.cleaner.preview_restore(&[id], false, false).unwrap();
    assert_eq!(preview.describe().items, []);
    // It is free in the preview, and taken when it matters.
    fs::remove_dir_all(world.path(MODULES)).unwrap();
    let preview = world.cleaner.preview_restore(&[id], false, false).unwrap();
    assert_eq!(preview.describe().items.len(), 1);
    world.write(&format!("{MODULES}/new.js"), b"new");
    let report = world.run(preview);
    assert_ne!(states(&report), [ItemState::Done], "{report:?}");
    assert_eq!(
        fs::read(world.path(MODULES).join("new.js")).unwrap(),
        b"new"
    );
    // And once it is free, the item comes back as it was.
    fs::remove_dir_all(world.path(MODULES)).unwrap();
    let report = world.run(world.cleaner.preview_restore(&[id], false, false).unwrap());
    assert_eq!(states(&report), [ItemState::Done], "{report:?}");
    assert_eq!(world.tree(MODULES), before);
}

#[test]
fn s9_the_journal_knows_every_step_before_it_happens() {
    let world = World::new();
    let seen = RefCell::new(Vec::new());
    let files = world.path("home/.local/share/Trash/files/node_modules");
    let report = world.run_with(world.preview(&[MODULES]), &|step| {
        // Another connection sees only what is written for good.
        let items = world.journal().journal().unwrap();
        assert_eq!(items.len(), 1);
        let is_moved = !world.path(MODULES).exists();
        assert_eq!(items[0].entry.path, world.path(MODULES));
        if step != Step::Closed {
            assert_eq!(items[0].state, ItemState::Started, "{step:?}");
            assert_eq!(items[0].trash_path.as_ref(), Some(&files), "{step:?}");
        }
        seen.borrow_mut().push((step, is_moved));
    });
    assert_eq!(states(&report), [ItemState::Done], "{report:?}");
    let expected = [
        (Step::Journaled, false),
        (Step::InfoWritten, false),
        (Step::Moved, true),
        (Step::Synced, true),
        (Step::Closed, true),
    ];
    assert_eq!(*seen.borrow(), expected);
    let journal = world.journal();
    assert_eq!(journal.journal().unwrap()[0].state, ItemState::Done);
    let runs = journal.runs().unwrap();
    assert_eq!((runs.len(), runs[0].action), (1, Action::Trash));
    assert!(runs[0].finished_at.is_some());
}

#[test]
fn s10_root_is_refused() {
    assert!(matches!(check_user(true), Err(CleanupError::Root)));
    assert!(check_user(false).is_ok());
}

#[test]
fn s11_a_choice_is_an_id_and_no_path() {
    use std::any::type_name;
    // The only ways to name something are ids of a scan and of the journal, and both are numbers.
    let ids = [type_name::<Choice>(), type_name::<ItemId>()];
    assert!(ids.iter().all(|name| name.starts_with("reclaimfs_core::")));
    let world = World::new();
    let unknown = world.cleaner.preview_purge(&[ItemId(7)]).unwrap();
    assert_eq!(unknown.describe().items, []);
}

#[test]
fn s12_cancelling_stops_before_the_next_item() {
    let world = World::new();
    let preview = world.preview(&[MODULES, MORE_MODULES]);
    let code = preview.describe().code;
    let approved = preview.approve(&code).unwrap();
    let cancel = CancelToken::default();
    let report = world
        .cleaner
        .run(approved, &cancel, |progress| {
            // While the first item is under way.
            if progress.done == 0 {
                let cancel = cancel.clone();
                std::thread::spawn(move || cancel.cancel()).join().unwrap();
            }
        })
        .unwrap();
    // The first one was either not started or finished, never left half done.
    assert_eq!(report.items[1].state, ItemState::Skipped, "{report:?}");
    assert!(report.stopped.is_some());
    assert!(report.items[1].path.exists());
    let first = &report.items[0];
    assert_eq!(first.state == ItemState::Done, !first.path.exists());
}

#[test]
fn moving_to_the_trash_and_back_gives_the_identical_tree() {
    let world = World::new();
    symlink("../b/index.js", world.path(MODULES).join("b/link")).unwrap();
    fs::set_permissions(
        world.path(MODULES).join("b/index.js"),
        fs::Permissions::from_mode(0o444),
    )
    .unwrap();
    let before = world.tree(MODULES);
    let report = world.run(world.preview(&[MODULES]));
    assert_eq!(states(&report), [ItemState::Done], "{report:?}");
    let history = world.cleaner.history().unwrap();
    assert_eq!(history.items[0].whereabouts, Whereabouts::InTrash);
    assert!(history.in_trash_bytes.unwrap() > 0);
    let back = world
        .cleaner
        .preview_restore(&[report.items[0].item], false, false);
    let report = world.run(back.unwrap());
    assert_eq!(states(&report), [ItemState::Done], "{report:?}");
    assert_eq!(world.tree(MODULES), before);
    let history = world.cleaner.history().unwrap();
    assert_eq!(history.items[0].whereabouts, Whereabouts::Restored);
    assert_eq!(history.in_trash_bytes, Some(0));
    let trash = world.path("home/.local/share/Trash");
    for part in ["files", "info"] {
        assert_eq!(fs::read_dir(trash.join(part)).unwrap().count(), 0, "{part}");
    }
}

/// Moves the packages of the first project to the trash, and says where they are there.
fn trashed(world: &World) -> (ItemId, PathBuf) {
    let id = world.run(world.preview(&[MODULES])).items[0].item;
    (id, world.path("home/.local/share/Trash/files/node_modules"))
}

fn purge(world: &World, ids: &[ItemId]) -> crate::RunReport {
    world.run(world.cleaner.preview_purge(ids).unwrap())
}

/// Removes an item, and lets `meanwhile` disturb that right after the first removal.
fn purge_partly(world: &World, id: ItemId, meanwhile: &dyn Fn()) -> crate::RunReport {
    let preview = world.cleaner.preview_purge(&[id]).unwrap();
    world.run_with(preview, &|step| {
        if step == Step::Moved {
            meanwhile();
        }
    })
}

/// Makes a removal stop: a new file in a folder whose names were read already, so that the folder is
/// not empty when it should be.
fn add_late(folder: &Path) {
    fs::write(folder.join("late"), "1").unwrap();
}

fn whereabouts(world: &World) -> Whereabouts {
    world.cleaner.history().unwrap().items[0].whereabouts
}

#[test]
fn a_purge_removes_read_only_folders_and_follows_no_symlink() {
    let world = World::new();
    let modules = world.path(MODULES);
    world.write("data/kept/letter.txt", b"mine");
    symlink(world.path("data/kept"), modules.join("b/folder")).unwrap();
    symlink(world.path("data/kept/letter.txt"), modules.join("b/file")).unwrap();
    world.write(&format!("{MODULES}/b/closed/deeper/file"), b"1");
    for folder in ["b/closed/deeper", "b/closed"] {
        fs::set_permissions(modules.join(folder), fs::Permissions::from_mode(0o500)).unwrap();
    }
    let kept = world.tree("data/kept");
    let (id, trashed) = trashed(&world);
    let report = purge(&world, &[id]);
    assert_eq!(states(&report), [ItemState::Done], "{report:?}");
    assert!(!trashed.exists());
    assert_eq!(world.tree("data/kept"), kept);
    assert_eq!(whereabouts(&world), Whereabouts::Purged);
}

#[test]
fn a_purge_manages_a_tree_that_is_deeper_than_a_path_can_be_long() {
    use rustix::fs::{Mode, OFlags, mkdirat, openat};
    let world = World::new();
    let mut preview = world.preview(&[MODULES]);
    let mut folder = std::os::fd::OwnedFd::from(fs::File::open(world.path(MODULES)).unwrap());
    for _ in 0..5_000 {
        mkdirat(&folder, "d", Mode::from_raw_mode(0o700)).unwrap();
        folder = openat(&folder, "d", OFlags::DIRECTORY, Mode::empty()).unwrap();
    }
    drop(folder);
    // A scan does not get that deep, so a plan would leave it out.
    let cancel = CancelToken::default();
    let too_deep = world.cleaner.preview(world.plan(&[MODULES]), &cancel);
    let left_out = too_deep.unwrap().describe().left_out;
    assert!(
        left_out[0].reasons[0].contains("could not read all"),
        "{left_out:?}"
    );
    point_at(&mut preview, &world.path(MODULES));
    let id = world.run_with(preview, &|_| {}).items[0].item;
    let trashed = world.path("home/.local/share/Trash/files/node_modules");
    assert!(trashed.exists());
    let report = purge(&world, &[id]);
    assert_eq!(states(&report), [ItemState::Done], "{report:?}");
    assert!(!trashed.exists());
}

#[test]
fn a_purge_manages_a_hundred_thousand_files_in_one_folder() {
    let world = World::new();
    let folder = world.path(MODULES).join("b");
    for number in 0..100_000 {
        fs::File::create_new(folder.join(number.to_string())).unwrap();
    }
    let (id, trashed) = trashed(&world);
    let report = purge(&world, &[id]);
    assert_eq!(states(&report), [ItemState::Done], "{report:?}");
    assert!(!trashed.exists());
}

#[test]
fn what_is_left_of_a_removal_that_stopped_can_be_removed_again() {
    let world = World::new();
    let (id, trashed) = trashed(&world);
    let report = purge_partly(&world, id, &|| add_late(&trashed));
    assert_eq!(states(&report), [ItemState::Failed], "{report:?}");
    let detail = report.items[0].detail.clone().unwrap();
    assert!(detail.contains("files and folders are left"), "{detail}");
    assert!(trashed.exists());
    let history = world.cleaner.history().unwrap();
    assert_eq!(history.items[0].whereabouts, Whereabouts::PartlyPurged);
    assert_eq!(history.items[0].detail, Some(detail));
    let remaining = history.in_trash_bytes.unwrap();
    assert!(remaining > 0);
    assert!(remaining < history.items[0].allocated_bytes);

    // What stopped it was not there before, so it does not go either.
    let preview = world.cleaner.preview_purge(&[id]).unwrap().describe();
    assert_eq!(preview.items, [], "{preview:?}");
    let reason = &preview.left_out[0].reasons[0];
    assert!(reason.contains("late came into it"), "{reason}");

    fs::remove_file(trashed.join("late")).unwrap();
    let preview = world.cleaner.preview_purge(&[id]).unwrap().describe();
    assert_eq!(preview.items.len(), 1, "{preview:?}");
    assert_ne!(preview.items[0].reasons, [""; 0]);
    let report = purge(&world, &[id]);
    assert_eq!(states(&report), [ItemState::Done], "{report:?}");
    assert!(!trashed.exists());
    assert_eq!(whereabouts(&world), Whereabouts::Purged);
}

#[test]
fn a_file_that_changes_while_its_folder_is_removed_stays() {
    let world = World::new();
    for number in 0..20 {
        world.write(&format!("{MODULES}/b/{number}.txt"), b"theirs");
    }
    let (id, trashed) = trashed(&world);
    // The same length and the same names, right after the first of them has gone.
    let report = purge_partly(&world, id, &|| {
        for number in 0..20 {
            let file = trashed.join(format!("b/{number}.txt"));
            if file.exists() {
                fs::write(file, "mine!!").unwrap();
            }
        }
    });
    assert_eq!(states(&report), [ItemState::Failed], "{report:?}");
    let detail = report.items[0].detail.as_deref().unwrap();
    assert!(detail.contains("is new in it or has changed"), "{detail}");
    assert!(fs::read_dir(trashed.join("b")).unwrap().count() >= 19);
    let preview = world.cleaner.preview_purge(&[id]).unwrap().describe();
    assert_eq!(preview.items, [], "{preview:?}");
}

#[test]
fn other_names_of_a_removed_file_are_still_known_when_it_is_tried_again() {
    let world = World::new();
    let modules = world.path(MODULES);
    // Whichever comes first, the other names change with it.
    for folder in ["a", "b", "c", "d"] {
        fs::create_dir_all(modules.join(folder)).unwrap();
        for number in 0..3 {
            let name = modules.join(format!("{folder}/{number}.bin"));
            match fs::hard_link(modules.join(format!("a/{number}.bin")), &name) {
                Ok(()) => {}
                Err(_) => fs::write(&name, vec![b'1'; 5_000]).unwrap(),
            }
        }
    }
    let (id, trashed) = trashed(&world);
    let report = purge_partly(&world, id, &|| add_late(&trashed));
    assert_eq!(states(&report), [ItemState::Failed], "{report:?}");
    assert!(world.journal().contents(id).unwrap().is_some());
    fs::remove_file(trashed.join("late")).unwrap();
    assert_eq!(states(&purge(&world, &[id])), [ItemState::Done]);
    assert!(!trashed.exists());
    assert_eq!(world.journal().contents(id).unwrap(), None);
}

#[test]
fn what_an_earlier_version_removed_a_part_of_is_left_to_the_desktop() {
    let world = World::new();
    let (id, trashed) = trashed(&world);
    purge_partly(&world, id, &|| add_late(&trashed));
    fs::remove_file(trashed.join("late")).unwrap();
    world.journal().forget_contents(id).unwrap();
    let preview = world.cleaner.preview_purge(&[id]).unwrap().describe();
    assert_eq!(preview.items, [], "{preview:?}");
}

#[test]
fn what_a_program_uses_in_the_trash_is_not_removed() {
    let world = World::new();
    let (id, trashed) = trashed(&world);
    let preview = world.cleaner.preview_purge(&[id]).unwrap();
    let mut program = Command::new("sleep")
        .arg("60")
        .current_dir(trashed.join("b"))
        .spawn()
        .unwrap();
    let report = world.run(preview);
    program.kill().unwrap();
    program.wait().unwrap();
    assert_eq!(states(&report), [ItemState::Skipped], "{report:?}");
    let detail = report.items[0].detail.as_deref().unwrap();
    assert!(
        detail.contains("A running program uses it: sleep"),
        "{detail}"
    );
    assert_eq!(states(&purge(&world, &[id])), [ItemState::Done]);
}

#[test]
fn only_a_removal_that_was_started_excuses_another_fingerprint() {
    let world = World::new();
    let (id, trashed) = trashed(&world);
    // Changed before a removal, which is therefore skipped and touches nothing.
    let preview = world.cleaner.preview_purge(&[id]).unwrap();
    fs::write(trashed.join("new"), "1").unwrap();
    assert_eq!(states(&world.run(preview)), [ItemState::Skipped]);
    let preview = world.cleaner.preview_purge(&[id]).unwrap().describe();
    assert_eq!(preview.items, [], "{preview:?}");
    assert_eq!(whereabouts(&world), Whereabouts::InTrash);
}

#[test]
fn an_item_is_removed_or_put_back_only_once() {
    let world = World::new();
    let (id, trashed) = trashed(&world);
    let second = world.cleaner.preview_purge(&[id, id]).unwrap();
    assert_eq!(second.describe().items.len(), 1);
    assert_eq!(states(&purge(&world, &[id])), [ItemState::Done]);
    assert_eq!(states(&world.run(second)), [ItemState::Skipped]);
    assert_eq!(whereabouts(&world), Whereabouts::Purged);

    let world = World::new();
    let (id, _) = self::trashed(&world);
    let back = world.cleaner.preview_restore(&[id], false, false).unwrap();
    assert_eq!(states(&world.run(back)), [ItemState::Done]);
    // Somebody else moves the same folder, untouched, to the same place again.
    fs::rename(world.path(MODULES), &trashed).unwrap();
    let preview = world.cleaner.preview_purge(&[id]).unwrap().describe();
    assert_eq!(preview.items, [], "{preview:?}");
}

#[test]
fn a_file_with_a_name_outside_gives_nothing_back() {
    let world = World::new();
    let file = world.path(MODULES).join("b/index.js");
    fs::hard_link(&file, world.path("data/kept.js")).unwrap();
    let (id, _) = trashed(&world);
    let preview = world.cleaner.preview_purge(&[id]).unwrap().describe();
    let item = &preview.items[0];
    let blocks = fs::metadata(world.path("data/kept.js")).unwrap().blocks() * 512;
    let expected = Reclaimable::Exact(item.allocated_bytes - blocks);
    assert_eq!((item.reclaimable, preview.freed_now), (expected, expected));
}

#[test]
fn a_file_linked_between_two_items_comes_back_with_both() {
    let world = World::new();
    let file = world.path(MODULES).join("b/index.js");
    fs::hard_link(&file, world.path(MORE_MODULES).join("b/shared.js")).unwrap();
    let report = world.run(world.preview(&[MODULES, MORE_MODULES]));
    let ids: Vec<_> = report.items.iter().map(|item| item.item).collect();
    let approvable = world.cleaner.preview_purge(&ids).unwrap();
    let preview = approvable.describe();
    let alone: u64 = preview
        .items
        .iter()
        .filter_map(|item| item.reclaimable.bytes())
        .sum();
    assert!(preview.freed_now.bytes().unwrap() > alone, "{preview:?}");
    assert_eq!(
        world.cleaner.history().unwrap().in_trash_bytes,
        preview.freed_now.bytes()
    );
    // Removing the first one changes the file for the second one, which nobody has touched.
    let report = world.run(approvable);
    assert_eq!(states(&report), [ItemState::Done; 2], "{report:?}");
}

#[test]
fn a_file_with_several_names_goes_with_all_of_them_or_stays() {
    let world = World::new();
    let content = vec![1; 100_000];
    world.write("data/one", &content);
    world.write("data/two", &content);
    fs::hard_link(world.path("data/two"), world.path("data/two again")).unwrap();
    let copies = ["data/two", "data/two again"];
    let preview = |plan| {
        let preview = world.cleaner.preview(plan, &CancelToken::default());
        preview.unwrap().describe()
    };

    let complete = preview(world.plan_with_copies(&[], &copies));
    assert_eq!(complete.items.len(), 2, "{complete:?}");
    let bytes = fs::metadata(world.path("data/two")).unwrap().blocks() * 512;
    assert_eq!(complete.freed_after_emptying, Reclaimable::Exact(bytes));

    // A name that is made after the plan keeps the space in use.
    let plan = world.plan_with_copies(&[MODULES], &copies);
    fs::hard_link(world.path("data/two"), world.path("home/three")).unwrap();
    let rest = preview(plan);
    assert_eq!(rest.items.len(), 1, "{rest:?}");
    assert_eq!(rest.left_out.len(), 2, "{rest:?}");
    assert!(rest.left_out[0].reasons[0].contains("another name"));
    assert_eq!(rest.freed_after_emptying, rest.items[0].reclaimable);
}

#[test]
fn what_comes_back_for_a_part_of_a_plan_is_a_lower_limit_if_files_may_be_shared() {
    let world = World::new();
    let shared = world.path(MODULES).join("b/index.js");
    fs::hard_link(&shared, world.path(MORE_MODULES).join("b/shared.js")).unwrap();
    let content = vec![1; 100_000];
    world.write("data/one", &content);
    world.write("data/two", &content);
    let plan = world.plan_with_copies(&[MODULES, MORE_MODULES], &["data/two"]);
    // The copy is refused, so the total of the plan does not count any more.
    fs::hard_link(world.path("data/two"), world.path("home/three")).unwrap();
    let preview = world.cleaner.preview(plan, &CancelToken::default());
    let preview = preview.unwrap().describe();
    let alone = preview.items.iter().map(|item| item.reclaimable.bytes());
    let alone: u64 = alone.map(Option::unwrap).sum();
    assert_eq!(preview.freed_after_emptying, Reclaimable::AtLeast(alone));
}

/// Packages from pnpm or uv are the same files in many projects and in a store.
#[test]
fn an_item_in_the_trash_is_still_the_same_when_other_names_of_its_files_go() {
    for action in [Action::Restore, Action::Purge] {
        let world = World::new();
        let shared = world.path("data/shared");
        world.write("data/shared", b"1");
        fs::hard_link(&shared, world.path(MODULES).join("b/shared")).unwrap();
        let (id, _) = trashed(&world);
        fs::remove_file(&shared).unwrap();
        let preview = if action == Action::Purge {
            world.cleaner.preview_purge(&[id]).unwrap()
        } else {
            world.cleaner.preview_restore(&[id], false, false).unwrap()
        };
        assert_eq!(preview.describe().left_out, [], "{action:?}");
        let report = world.run(preview);
        assert_eq!(states(&report), [ItemState::Done], "{report:?}");
    }
}

#[test]
fn every_number_that_is_asked_for_is_answered_once() {
    let world = World::new();
    let (id, _) = trashed(&world);
    purge(&world, &[id]);
    // The removal has a row of its own, which moved nothing. The last number is not in the journal.
    let (row, unknown) = (ItemId(id.0 + 1), ItemId(id.0 + 9));
    let asked = [unknown, row, unknown, row, id, id];
    for preview in [
        world.cleaner.preview_purge(&asked),
        world.cleaner.preview_restore(&asked, false, false),
    ] {
        let preview = preview.unwrap().describe();
        assert_eq!(preview.items, [], "{preview:?}");
        let reasons: Vec<_> = preview
            .left_out
            .iter()
            .map(|left| &left.reasons[0])
            .collect();
        assert_eq!(reasons.len(), 3, "{preview:?}");
        assert_eq!(
            reasons[0],
            &format!("The journal has no item with the number {}.", unknown.0)
        );
    }
}

/// Enters a file as moved to the trash, as a duplicate of `stays` if there is one.
fn moved_file(world: &World, name: &str, stays: Option<&Path>, volume: Option<&str>) -> ItemId {
    let path = world.path(&format!("data/{name}"));
    let trashed = world.path(&format!("home/.local/share/Trash/files/{name}"));
    world.write(
        &format!("home/.local/share/Trash/files/{name}"),
        b"same content",
    );
    world.write(
        &format!("home/.local/share/Trash/info/{name}.trashinfo"),
        b"",
    );
    let mounts = Mounts::read().unwrap();
    let held = hold(&mounts, &trashed, &CancelToken::default()).unwrap();
    let entry = NewItem {
        origin: None,
        what: "Duplicate file".to_owned(),
        path,
        stays: stays.map(Path::to_path_buf),
        volume_key: volume.map_or_else(|| volume_key(&trashed).unwrap(), str::to_owned),
        inode: held.identity.inode,
        fingerprint: held.fingerprint.lasting,
        allocated_bytes: 4096,
    };
    let mut journal = world.journal();
    let (_, ids) = journal
        .begin_run(Action::Trash, [0; 32], None, &[entry], 0)
        .unwrap();
    for state in [ItemState::Started, ItemState::Done] {
        journal
            .set_item_state(ids[0], state, Some(&trashed), None, 0)
            .unwrap();
    }
    ids[0]
}

#[test]
fn a_duplicate_is_removed_only_while_the_copy_that_stayed_is_as_it_was() {
    let cases: [(&str, Option<&[u8]>, &str); 3] = [
        ("gone", None, "is gone"),
        ("longer", Some(b"same content, and more"), "not the same"),
        ("edited", Some(b"SAME CONTENT"), "not the same"),
    ];
    for (what, contents, reason) in cases {
        let world = World::new();
        let stays = world.path("data/stays.txt");
        world.write("data/stays.txt", b"same content");
        let id = moved_file(&world, "copy.txt", Some(&stays), None);
        let preview = world.cleaner.preview_purge(&[id]).unwrap();
        assert_eq!(preview.describe().items.len(), 1, "{what}");
        match contents {
            Some(contents) => fs::write(&stays, contents).unwrap(),
            None => fs::remove_file(&stays).unwrap(),
        }
        let report = world.run(preview);
        assert_eq!(states(&report), [ItemState::Skipped], "{what}: {report:?}");
        let detail = report.items[0].detail.as_deref().unwrap();
        assert!(detail.contains(reason), "{what}: {detail}");
        assert!(
            world
                .path("home/.local/share/Trash/files/copy.txt")
                .exists()
        );
    }
    let world = World::new();
    world.write("data/stays.txt", b"same content");
    let id = moved_file(
        &world,
        "copy.txt",
        Some(&world.path("data/stays.txt")),
        None,
    );
    assert_eq!(states(&purge(&world, &[id])), [ItemState::Done]);
}

#[test]
fn s5_purge_spares_a_file_replaced_after_the_journal_write() {
    let world = World::new();
    world.write("data/stays", b"same content");
    let id = moved_file(&world, "copy", Some(&world.path("data/stays")), None);
    let preview = world.cleaner.preview_purge(&[id]).unwrap();
    let file = world.path("home/.local/share/Trash/files/copy");
    let report = world.run_with(preview, &|step| {
        if step == Step::Journaled {
            fs::rename(&file, world.path("data/back")).unwrap();
            fs::write(&file, b"different!!!").unwrap();
        }
    });
    assert_eq!(fs::read(file).unwrap(), b"different!!!");
    assert_eq!(states(&report), [ItemState::Skipped]);
    let later = world.journal().journal_items_from(id).unwrap();
    assert_eq!(later[0].state, ItemState::Skipped);
}

#[test]
fn s5_purge_spares_a_directory_replaced_after_its_last_child() {
    let world = World::new();
    let mut preview = world.preview(&[MODULES]);
    world.write("data/folder/only", b"one");
    point_at(&mut preview, &world.path("data/folder"));
    let id = world.run_with(preview, &|_| {}).items[0].item;
    let folder = world.path("home/.local/share/Trash/files/folder");
    let report = purge_partly(&world, id, &|| {
        fs::rename(&folder, world.path("data/back")).unwrap();
        fs::create_dir(&folder).unwrap();
    });
    assert!(folder.is_dir());
    assert_eq!(states(&report), [ItemState::Failed]);
    let later = world.journal().journal_items_from(id).unwrap();
    assert_eq!(later[0].state, ItemState::Failed);
}

#[test]
fn the_history_finds_a_changed_item_but_purge_refuses_it() {
    let world = World::new();
    let (id, trashed) = trashed(&world);
    fs::write(trashed.join("b/index.js"), "changed").unwrap();
    assert_eq!(whereabouts(&world), Whereabouts::InTrash);
    let preview = world.cleaner.preview_purge(&[id]).unwrap().describe();
    assert_eq!(preview.items, [], "{preview:?}");

    let info = world.path("home/.local/share/Trash/info/node_modules.trashinfo");
    fs::remove_file(info).unwrap();
    let item = world.cleaner.history().unwrap().items.remove(0);
    assert_eq!(item.whereabouts, Whereabouts::InTrash);
    assert!(item.detail.unwrap().contains("does not list it"));
    fs::rename(&trashed, world.path("data/taken-out")).unwrap();
    assert_eq!(whereabouts(&world), Whereabouts::Gone);
}

#[test]
fn what_is_on_a_volume_that_is_not_mounted_is_not_called_gone() {
    let world = World::new();
    let stays = world.path("data/stays.txt");
    moved_file(&world, "here.txt", Some(&stays), None);
    let away = moved_file(&world, "away.txt", Some(&stays), Some("uuid:another"));
    let history = world.cleaner.history().unwrap();
    let found: Vec<_> = history.items.iter().map(|item| item.whereabouts).collect();
    assert_eq!(found, [Whereabouts::Unreachable, Whereabouts::InTrash]);
    assert_eq!(history.in_trash_bytes, None);
    world.write("data/stays.txt", b"same content");
    for preview in [
        world.cleaner.preview_restore(&[away], false, false),
        world.cleaner.preview_purge(&[away]),
    ] {
        let shown = preview.unwrap().describe();
        assert_eq!(shown.items, []);
        assert!(shown.left_out[0].reasons[0].contains("volume"));
    }
    for name in ["here.txt", "away.txt"] {
        let trash = world.path("home/.local/share/Trash/files");
        fs::remove_file(trash.join(name)).unwrap();
    }
    let history = world.cleaner.history().unwrap();
    let found: Vec<_> = history.items.iter().map(|item| item.whereabouts).collect();
    assert_eq!(found, [Whereabouts::Unreachable, Whereabouts::Gone]);
    assert_eq!(history.in_trash_bytes, None);
}

#[test]
fn s7_a_partial_purge_cannot_resume_on_another_volume() {
    let world = World::new();
    let (id, folder) = trashed(&world);
    let report = purge_partly(&world, id, &|| add_late(&folder));
    assert_eq!(states(&report), [ItemState::Failed]);
    fs::remove_file(folder.join("late")).unwrap();
    assert_eq!(
        world
            .cleaner
            .preview_purge(&[id])
            .unwrap()
            .describe()
            .items
            .len(),
        1
    );
    let changed = rusqlite::Connection::open(world.database())
        .unwrap()
        .execute(
            "UPDATE cleanup_item SET volume_key = 'uuid:another' WHERE id = ?1",
            [id.0],
        )
        .unwrap();
    assert_eq!(changed, 1);
    assert_eq!(whereabouts(&world), Whereabouts::Unreachable);
    for preview in [
        world.cleaner.preview_restore(&[id], false, false),
        world.cleaner.preview_purge(&[id]),
    ] {
        let shown = preview.unwrap().describe();
        assert_eq!(shown.items, []);
        assert!(shown.left_out[0].reasons[0].contains("volume"));
    }
}

#[test]
fn an_inaccessible_trash_is_not_mistaken_for_an_empty_one() {
    let world = World::new();
    let (_, folder) = trashed(&world);
    let files = folder.parent().unwrap();
    fs::set_permissions(files, fs::Permissions::from_mode(0o000)).unwrap();
    let history = world.cleaner.history().unwrap();
    fs::set_permissions(files, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(history.items[0].whereabouts, Whereabouts::Unreachable);
    assert_eq!(history.in_trash_bytes, None);
    assert!(folder.exists());
}

#[test]
fn a_partial_item_that_cannot_be_measured_is_reported_as_unknown() {
    let world = World::new();
    let (id, folder) = trashed(&world);
    let report = purge_partly(&world, id, &|| add_late(&folder));
    assert_eq!(states(&report), [ItemState::Failed]);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
    let history = world.cleaner.history().unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    let item = &history.items[0];
    assert_eq!(item.whereabouts, Whereabouts::PartlyPurged);
    assert_eq!(history.in_trash_bytes, None);
    assert!(item.detail.as_deref().unwrap().contains("unknown"));
    assert!(world.cleaner.history().unwrap().in_trash_bytes.is_some());
}

#[test]
fn s7_restore_and_purge_check_the_volume_again_when_running() {
    let world = World::new();
    let (id, folder) = trashed(&world);
    for mut preview in [
        world.cleaner.preview_restore(&[id], false, false).unwrap(),
        world.cleaner.preview_purge(&[id]).unwrap(),
    ] {
        preview.items[0].entry.volume_key = "uuid:another".to_owned();
        let report = world.run(preview);
        assert_eq!(states(&report), [ItemState::Skipped], "{report:?}");
        assert!(folder.exists());
    }
}

#[test]
fn a_history_of_a_thousand_items_is_read_quickly() {
    let world = World::new();
    let stays = world.path("data/stays.txt");
    for number in 0..1_000 {
        moved_file(&world, &format!("{number}.txt"), Some(&stays), None);
    }
    // Half of them were taken out of the trash, which must not take long either.
    for number in 0..500 {
        let trashed = format!("home/.local/share/Trash/files/{number}.txt");
        fs::remove_file(world.path(&trashed)).unwrap();
    }
    let start = std::time::Instant::now();
    let history = world.cleaner.history().unwrap();
    let taken = start.elapsed();
    let gone = history
        .items
        .iter()
        .filter(|item| item.whereabouts == Whereabouts::Gone);
    assert_eq!((history.items.len(), gone.count()), (1_000, 500));
    // Far above what it takes, for a busy machine.
    assert!(taken < Duration::from_secs(2), "{taken:?}");
}

// ---- What a review of the crate found ----

#[test]
fn a_purge_leaves_what_came_into_the_item_after_the_last_check() {
    let world = World::new();
    let (id, trashed) = trashed(&world);
    let preview = world.cleaner.preview_purge(&[id]).unwrap();
    let report = world.run_with(preview, &|step| {
        if step == Step::Journaled {
            fs::write(trashed.join("b/letter.txt"), "mine").unwrap();
        }
    });
    assert!(trashed.join("b/letter.txt").exists(), "{report:?}");
}

#[test]
fn what_is_left_is_not_removed_again_if_a_folder_was_moved_into_it() {
    let world = World::new();
    world.write("data/letters/letter.txt", b"mine");
    let (id, trashed) = trashed(&world);
    purge_partly(&world, id, &|| add_late(&trashed));
    fs::remove_file(trashed.join("late")).unwrap();
    assert_eq!(world.cleaner.preview_purge(&[id]).unwrap().items.len(), 1);
    fs::rename(world.path("data/letters"), trashed.join("letters")).unwrap();
    let preview = world.cleaner.preview_purge(&[id]).unwrap().describe();
    assert_eq!(preview.items, [], "{preview:?}");
    let reason = &preview.left_out[0].reasons[0];
    assert!(reason.contains("letters came into it"), "{reason}");
}

#[test]
fn a_preview_does_not_show_less_than_what_goes() {
    let world = World::new();
    let plan = world.plan(&[MODULES]);
    world.write(&format!("{MODULES}/b/results.csv"), &vec![b'1'; 1_000_000]);
    let preview = world.cleaner.preview(plan, &CancelToken::default());
    let preview = preview.unwrap().describe();
    assert_eq!(preview.items, [], "{preview:?}");
    let reason = &preview.left_out[0].reasons[0];
    assert!(reason.contains("Scan again"), "{reason}");
    assert_eq!(world.preview(&[MODULES]).items.len(), 1);
}

#[test]
fn the_amount_that_is_expected_back_leaves_out_what_was_not_removed() {
    let world = World::new();
    let ids: Vec<_> = world
        .run(world.preview(&[MODULES, MORE_MODULES]))
        .items
        .iter()
        .map(|item| item.item)
        .collect();
    let preview = world.cleaner.preview_purge(&ids).unwrap();
    let all = preview.describe().freed_now;
    // The first one is not as it was, so it stays.
    let first = world.path("home/.local/share/Trash/files/node_modules");
    fs::write(first.join("new.js"), "1").unwrap();
    let report = world.run(preview);
    let mut found = states(&report);
    found.sort_by_key(|state| format!("{state:?}"));
    assert_eq!(found, [ItemState::Done, ItemState::Skipped], "{report:?}");
    assert_ne!(report.expected, all);
}

#[test]
fn what_can_be_put_back_is_not_called_gone() {
    let world = World::new();
    let (id, _) = trashed(&world);
    let info = world.path("home/.local/share/Trash/info/node_modules.trashinfo");
    fs::remove_file(info).unwrap();
    let back = world.cleaner.preview_restore(&[id], false, false).unwrap();
    assert_eq!(back.describe().items.len(), 1);
    assert_ne!(whereabouts(&world), Whereabouts::Gone);
}

#[test]
fn a_folder_that_is_taken_out_during_a_purge_is_left_alone() {
    let world = World::new();
    for number in 0..20 {
        world.write(&format!("{MODULES}/b/{number}.txt"), b"wanted after all");
    }
    // Only `b` is in it, so the first file that goes is one of `b`, whatever the order.
    fs::remove_file(world.path(MODULES).join(".package-lock.json")).unwrap();
    let (id, trashed) = trashed(&world);
    let saved = world.path("data/saved");
    let left = std::cell::Cell::new(0);
    let count = || fs::read_dir(&saved).unwrap().count();
    let report = purge_partly(&world, id, &|| {
        fs::rename(trashed.join("b"), &saved).unwrap();
        left.set(count());
    });
    assert!(left.get() > 10, "{report:?}");
    assert_eq!(count(), left.get(), "{report:?}");
    let detail = report.items[0].detail.as_deref().unwrap();
    assert!(
        detail.contains("a folder in it was taken out while"),
        "{detail}"
    );
    // What is still in the trash can go.
    let preview = world.cleaner.preview_purge(&[id]).unwrap();
    assert_eq!(world.run(preview).items[0].state, ItemState::Done);
    assert_eq!(count(), left.get());
}

#[test]
fn a_folder_that_is_taken_out_before_its_turn_is_left_alone() {
    let world = World::new();
    for name in ["c", "d"] {
        for number in 0..20 {
            world.write(
                &format!("{MODULES}/{name}/{number}.txt"),
                b"wanted after all",
            );
        }
    }
    let (id, trashed) = trashed(&world);
    let saved = world.path("data/saved");
    let count = |path: &Path| fs::read_dir(path).unwrap().count();
    let taken = std::cell::Cell::new("");
    let report = purge_partly(&world, id, &|| {
        // One of the two has not lost a file yet. Which one depends on the order of the filesystem.
        let whole = |name: &&str| count(&trashed.join(name)) == 20;
        taken.set(["c", "d"].into_iter().find(whole).unwrap());
        fs::rename(trashed.join(taken.get()), &saved).unwrap();
    });
    assert_eq!(count(&saved), 20, "{report:?}");
    assert_eq!(report.items[0].state, ItemState::Failed, "{report:?}");
    let detail = report.items[0].detail.as_deref().unwrap();
    let expected = format!("{} was taken out while", taken.get());
    assert!(detail.contains(&expected), "{detail}");
    let preview = world.cleaner.preview_purge(&[id]).unwrap();
    assert_eq!(world.run(preview).items[0].state, ItemState::Done);
    assert_eq!(count(&saved), 20);
}

#[test]
fn an_item_that_is_taken_out_during_a_purge_is_left_alone() {
    // From the item itself, from a folder far below it, and with a name between the two.
    for inside in ["", "b/", "b/c/d/e/"] {
        let world = World::new();
        for number in 0..20 {
            world.write(
                &format!("{MODULES}/{inside}{number}.txt"),
                b"wanted after all",
            );
        }
        let (id, trashed) = trashed(&world);
        let saved = world.path("data/saved");
        let before = std::cell::RefCell::new(None);
        let report = purge_partly(&world, id, &|| {
            fs::rename(&trashed, &saved).unwrap();
            before.replace(Some(world.tree("data/saved")));
        });
        assert_eq!(Some(world.tree("data/saved")), before.take(), "{report:?}");
        assert_eq!(report.items[0].state, ItemState::Failed, "{report:?}");
        assert_eq!(whereabouts(&world), Whereabouts::Gone);
    }
}

#[test]
fn after_a_stop_it_says_what_has_to_be_taken_out_first() {
    let world = World::new();
    let (id, trashed) = trashed(&world);
    let report = purge_partly(&world, id, &|| add_late(&trashed));
    let detail = report.items[0].detail.as_deref().unwrap();
    let preview = world.cleaner.preview_purge(&[id]).unwrap().describe();
    let is_possible = !preview.items.is_empty();
    assert_eq!(
        detail.contains("You can remove it again"),
        is_possible,
        "{detail}"
    );
}

#[test]
fn a_preview_notices_a_larger_file_with_several_names() {
    let world = World::new();
    world.write(&format!("{MODULES}/b/results"), b"1");
    let first = world.path(MODULES).join("b/results");
    fs::hard_link(&first, world.path(MODULES).join("b/again")).unwrap();
    let plan = world.plan(&[MODULES]);
    fs::write(&first, vec![b'1'; 1_000_000]).unwrap();
    let preview = world.cleaner.preview(plan, &CancelToken::default());
    let preview = preview.unwrap().describe();
    assert_eq!(preview.items, [], "{preview:?}");
}

#[test]
fn a_removal_that_stopped_before_the_first_file_removed_nothing() {
    let world = World::new();
    let (id, _) = trashed(&world);
    let files = "home/.local/share/Trash/files";
    let preview = world.cleaner.preview_purge(&[id]).unwrap();
    let report = world.run_with(preview, &|step| {
        if step == Step::Journaled {
            for path in world.tree(files).into_keys() {
                let path = world.path(files).join(path);
                if path.is_file() {
                    fs::write(path, "changed").unwrap();
                }
            }
        }
    });
    assert_eq!(states(&report), [ItemState::Skipped]);
    let detail = report.items[0].detail.as_deref().unwrap();
    assert!(detail.contains("Could not remove it"), "{detail}");
    assert_eq!(whereabouts(&world), Whereabouts::InTrash);
    let back = world.cleaner.preview_restore(&[id], false, false).unwrap();
    let reason = &back.describe().left_out[0].reasons[0];
    assert!(!reason.contains("A part of it was removed"), "{reason}");
}

#[test]
fn what_is_moved_with_the_whole_trash_during_a_purge_is_left_alone() {
    for moved in ["home/.local/share/Trash/files", "home/.local/share/Trash"] {
        let world = World::new();
        for number in 0..20 {
            world.write(&format!("{MODULES}/b/{number}.txt"), b"wanted after all");
        }
        let (id, _) = trashed(&world);
        let before = std::cell::RefCell::new(None);
        let report = purge_partly(&world, id, &|| {
            fs::rename(world.path(moved), world.path("data/saved")).unwrap();
            before.replace(Some(world.tree("data/saved")));
        });
        assert_eq!(Some(world.tree("data/saved")), before.take(), "{report:?}");
    }
}
