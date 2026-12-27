//! A journal in a portable folder that another computer wrote. Here it even has the same paths and the
//! same volume, as on two computers that were set up from one image.

use std::fs;
use std::path::PathBuf;

use reclaimfs_core::detect::Places;
use reclaimfs_core::store::journal::{ItemId, ItemState};
use rusqlite::Connection;

use crate::run::Step;
use crate::testing::{MODULES, MORE_MODULES, World};
use crate::{Cleaner, ELSEWHERE, Whereabouts};

/// Puts the journal of a world into a portable folder.
fn portable(world: &mut World) -> PathBuf {
    let database = world.path("stick/reclaimfs-data/reclaimfs.db");
    world.cleaner = Cleaner::new(
        None,
        Places {
            home: Some(world.path("home")),
            ..Places::default()
        },
        database.clone(),
        world.path("home/.local/share"),
    );
    database
}

#[expect(
    clippy::disallowed_methods,
    reason = "changes the journal in the directory of this test"
)]
fn move_to_another_computer(database: &PathBuf) {
    let connection = Connection::open(database).unwrap();
    let rows = connection
        .execute("UPDATE cleanup_run SET computer = zeroblob(32)", [])
        .unwrap();
    assert!(rows > 0);
}

fn trashed(world: &World, folder: &str) -> ItemId {
    let report = world.run(world.preview(&[folder]));
    assert_eq!(report.items[0].state, ItemState::Done, "{report:?}");
    report.items[0].item
}

fn refusal(preview: &crate::Preview) -> Vec<String> {
    let shown = preview.describe();
    assert_eq!(shown.items, []);
    shown.left_out[0].reasons.clone()
}

#[test]
fn what_another_computer_moved_is_neither_gone_nor_restored_or_purged() {
    let mut world = World::new();
    let database = portable(&mut world);
    let kept = trashed(&world, MODULES);
    let emptied = trashed(&world, MORE_MODULES);
    // Only one of them is missing from the trash here.
    world.rename("home/.local/share/Trash/files/node_modules.2", "emptied");
    move_to_another_computer(&database);

    let history = world.cleaner.history().unwrap();
    for item in &history.items {
        assert_eq!(item.whereabouts, Whereabouts::Elsewhere, "{item:?}");
        assert_eq!(item.detail.as_deref(), Some(ELSEWHERE));
    }
    assert_eq!(history.items.len(), 2);
    assert_eq!(history.in_trash_bytes, Some(0));

    for id in [kept, emptied] {
        let restore = world.cleaner.preview_restore(&[id], false, false).unwrap();
        assert_eq!(refusal(&restore), [ELSEWHERE]);
        let purge = world.cleaner.preview_purge(&[id]).unwrap();
        assert_eq!(refusal(&purge), [ELSEWHERE]);
    }
    assert!(
        world
            .path("home/.local/share/Trash/files/node_modules/b/index.js")
            .exists()
    );
}

#[test]
fn the_same_journal_still_works_where_it_was_made() {
    let mut world = World::new();
    portable(&mut world);
    let id = trashed(&world, MODULES);
    let history = world.cleaner.history().unwrap();
    assert_eq!(history.items[0].whereabouts, Whereabouts::InTrash);
    let preview = world.cleaner.preview_restore(&[id], false, false).unwrap();
    assert_eq!(world.run(preview).items[0].state, ItemState::Done);
    assert!(world.path(MODULES).exists());
}

#[test]
fn outside_of_a_portable_folder_the_note_changes_nothing() {
    let world = World::new();
    trashed(&world, MODULES);
    move_to_another_computer(&world.path("home/.local/share/reclaimfs/reclaimfs.db"));
    let history = world.cleaner.history().unwrap();
    assert_eq!(history.items[0].whereabouts, Whereabouts::InTrash);
}

#[test]
fn what_another_computer_left_open_stays_open() {
    let mut world = World::new();
    let database = portable(&mut world);
    // As after a power failure right after the move: the journal says `started`.
    let preview = world.preview(&[MODULES]);
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        world.run_with(preview, &|step| {
            assert!(step != Step::Moved, "stopped on purpose");
        });
    }));
    assert!(stopped.is_err());
    // There is nothing of it here, neither at its place nor in the trash.
    fs::create_dir(world.path("moved")).unwrap();
    world.rename("home/.local/share/Trash/files/node_modules", "moved/it");
    move_to_another_computer(&database);

    assert_eq!(world.cleaner.recover().unwrap(), 0);
    let journal = world.journal().journal().unwrap();
    assert_eq!(journal[0].state, ItemState::Started);
    let history = world.cleaner.history().unwrap();
    assert_eq!(history.items[0].whereabouts, Whereabouts::Elsewhere);
}
