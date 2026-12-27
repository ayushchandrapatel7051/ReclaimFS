//! What recovery makes of an interrupted run, and that only one cleanup runs at a time.
//!
//! A process that ends keeps what it wrote in the memory of the system, so these tests do not show that
//! anything survives a power failure. That rests on the order of the syncs: the journal commits with
//! `synchronous = FULL`, a test of the core checks that, and `run.rs` syncs the info file and its folder
//! before the move, and both folders before the journal says `done`. The order was also looked at with
//! `strace -f -e trace=fsync,fdatasync,renameat2`.

#![expect(
    clippy::disallowed_methods,
    reason = "the tests change files that they created"
)]

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::mem::ManuallyDrop;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use reclaimfs_core::scan::CancelToken;
use reclaimfs_core::store::journal::{Action, Item, ItemId, ItemState, NewItem};
use reclaimfs_core::volumes;

use crate::run::Step;
use crate::testing::{Found, MODULES, MORE_MODULES, World};
use crate::{CleanupError, Preview, lock};

const WORLD: &str = "RECLAIMFS_TEST_WORLD";
const ACTION: &str = "RECLAIMFS_TEST_ACTION";
const STEP: &str = "RECLAIMFS_TEST_STEP";
const ITEMS: [&str; 2] = [MODULES, MORE_MODULES];

type Tree = BTreeMap<PathBuf, Found>;

// ---- The other process ----

/// Starts this test program again to run one of the ignored tests below.
fn helper(name: &str, world: &World, more: &[(&str, String)]) -> Child {
    Command::new(env::current_exe().unwrap())
        .args([
            &format!("recover::tests::{name}"),
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env(WORLD, world.path(""))
        .envs(more.iter().map(|(key, value)| (key, value)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// The world of the test that started this process. It is not dropped here, which would remove it.
fn given_world() -> Option<ManuallyDrop<World>> {
    let root = env::var_os(WORLD)?;
    Some(ManuallyDrop::new(World::at(PathBuf::from(root))))
}

/// Waits for a line of the other process that ends like this.
fn wait_for(child: &mut Child, end: &str) {
    let mut output = BufReader::new(child.stdout.as_mut().unwrap());
    let mut line = String::new();
    while !line.trim_end().ends_with(end) {
        line.clear();
        assert_ne!(output.read_line(&mut line).unwrap(), 0, "the helper ended");
    }
}

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{line}").unwrap();
    out.flush().unwrap();
}

/// Not a test of its own: carries out one action and ends at one step of the first item.
#[test]
#[ignore = "started by the tests that look at what it leaves behind"]
fn ends_at_a_step() {
    let Some(world) = given_world() else {
        return;
    };
    // No report of a crash is wanted for this one.
    rustix::process::set_dumpable_behavior(rustix::process::DumpableBehavior::NotDumpable).unwrap();
    let wanted = env::var(STEP).unwrap();
    let preview = match env::var(ACTION).unwrap().as_str() {
        "Trash" => world.preview(&ITEMS),
        "Restore" => restore_of(&world, &in_trash(&world)),
        _ => world.cleaner.preview_purge(&in_trash(&world)).unwrap(),
    };
    world.run_with(preview, &|step| {
        if format!("{step:?}") == wanted {
            std::process::abort();
        }
    });
}

/// Not a test of its own: moves both items to the trash and back until it is killed.
#[test]
#[ignore = "started by the test that kills it"]
fn goes_back_and_forth() {
    let Some(world) = given_world() else {
        return;
    };
    let mut is_first = true;
    // Ends by itself if the test that started it is gone.
    for _ in 0..200 {
        let here: Vec<_> = ITEMS
            .into_iter()
            .filter(|item| world.path(item).exists())
            .collect();
        if !here.is_empty() {
            let preview = world.preview(&here);
            // From here on there is always a run under way, or one about to start.
            if std::mem::take(&mut is_first) {
                say("ready");
            }
            world.run_with(preview, &|_| {});
        }
        let preview = restore_of(&world, &in_trash(&world));
        if std::mem::take(&mut is_first) {
            say("ready");
        }
        world.run_with(preview, &|_| {});
    }
}

/// Not a test of its own: holds the lock until its input ends.
#[test]
#[ignore = "started by the test of the lock"]
fn holds_the_lock() {
    let Some(world) = given_world() else {
        return;
    };
    let _lock = lock::take(world.database()).unwrap();
    say("locked");
    let _ = std::io::stdin().read(&mut [0]);
}

// ---- Looking at what is there ----

fn rows(world: &World) -> Vec<Item> {
    world.journal().journal().unwrap()
}

fn row(world: &World, id: ItemId) -> Item {
    world.journal().journal_item(id).unwrap().unwrap()
}

/// The rows of the items that are in the trash, as the journal says.
fn in_trash(world: &World) -> Vec<ItemId> {
    let mut there = BTreeMap::new();
    for row in rows(world) {
        match (row.action, row.state) {
            (Action::Trash, ItemState::Done) => {
                there.insert(row.entry.path, row.id);
            }
            (Action::Restore | Action::Purge, ItemState::Done) => {
                there.remove(&row.entry.path);
            }
            _ => {}
        }
    }
    there.into_values().collect()
}

fn restore_of(world: &World, ids: &[ItemId]) -> Preview {
    world.cleaner.preview_restore(ids, false, false).unwrap()
}

fn trash(world: &World) -> PathBuf {
    world.path("home/.local/share/Trash")
}

fn names(directory: &Path) -> Vec<PathBuf> {
    fs::read_dir(directory).map_or_else(
        |_| Vec::new(),
        |entries| entries.map(|entry| entry.unwrap().path()).collect(),
    )
}

fn tree_at(world: &World, path: &Path) -> Tree {
    let inside = path.strip_prefix(world.path("")).unwrap();
    world.tree(inside.to_str().unwrap())
}

/// Every item is at exactly one place, where the journal says, and as it was. Nothing is left open, the
/// trash lists everything that is in it, and it lists nothing else but files that never got their text.
fn assert_true_to_disk(world: &World, before: &[Tree; 2], context: &str) {
    for row in rows(world) {
        assert!(
            !matches!(row.state, ItemState::Approved | ItemState::Started),
            "{context}: {row:?}"
        );
    }
    let trashed: Vec<_> = in_trash(world)
        .into_iter()
        .map(|id| row(world, id))
        .collect();
    for (item, before) in ITEMS.into_iter().zip(before) {
        let path = world.path(item);
        let in_trash = trashed.iter().find(|row| row.entry.path == path);
        let purged = rows(world).iter().any(|row| {
            row.action == Action::Purge && row.state == ItemState::Done && row.entry.path == path
        });
        match in_trash {
            Some(row) => {
                assert!(!path.exists(), "{context}: {item} is there twice");
                let there = tree_at(world, row.trash_path.as_ref().unwrap());
                assert_eq!(&there, before, "{context}: {item} in the trash");
            }
            None if purged => assert!(!path.exists(), "{context}: {item}"),
            None => assert_eq!(&tree_at(world, &path), before, "{context}: {item}"),
        }
    }
    let files = names(&trash(world).join("files"));
    assert_eq!(files.len(), trashed.len(), "{context}: {files:?}");
    let info = trash(world).join("info");
    for name in files {
        let mut listed = name.file_name().unwrap().to_owned();
        listed.push(".trashinfo");
        assert!(info.join(listed).exists(), "{context}: {name:?}");
    }
    for entry in names(&info) {
        let name = entry.file_stem().unwrap();
        let has_item = trash(world).join("files").join(name).exists();
        assert!(
            has_item || fs::metadata(&entry).unwrap().len() == 0,
            "{context}: {entry:?} lists nothing"
        );
    }
}

fn trees(world: &World) -> [Tree; 2] {
    ITEMS.map(|item| world.tree(item))
}

// ---- A crash at every step ----

/// Every step that an action passes.
fn steps(action: Action) -> &'static [Step] {
    use Step::{Closed, InfoRemoved, InfoWritten, Journaled, Moved, Synced};
    match action {
        Action::Trash => &[Journaled, InfoWritten, Moved, Synced, Closed],
        Action::Restore => &[Journaled, Moved, Synced, InfoRemoved, Closed],
        Action::Purge => &[Journaled, Moved, InfoRemoved, Synced, Closed],
    }
}

#[test]
fn after_a_crash_at_any_step_the_journal_says_what_is_true() {
    for action in [Action::Trash, Action::Restore, Action::Purge] {
        for &step in steps(action) {
            crash_and_recover(action, step);
        }
    }
}

fn crash_and_recover(action: Action, step: Step) {
    let context = format!("{action:?} at {step:?}");
    let world = World::new();
    let before = trees(&world);
    if action != Action::Trash {
        world.run_with(world.preview(&ITEMS), &|_| {});
    }
    let earlier = rows(&world).len();
    let child = helper(
        "ends_at_a_step",
        &world,
        &[(ACTION, format!("{action:?}")), (STEP, format!("{step:?}"))],
    );
    let ended = child.wait_with_output().unwrap();
    assert_eq!(
        ended.status.signal(),
        Some(6),
        "{context}: {}{}",
        String::from_utf8_lossy(&ended.stdout),
        String::from_utf8_lossy(&ended.stderr)
    );

    let open = if step == Step::Closed { 1 } else { 2 };
    assert_eq!(world.cleaner.recover().unwrap(), open, "{context}");
    assert_eq!(world.cleaner.recover().unwrap(), 0, "{context}: again");

    let new = rows(&world).split_off(earlier);
    let (first, second) = (&new[0], &new[1]);
    let expected = match (action, step) {
        // Nothing was removed yet.
        (Action::Purge, Step::Journaled) => ItemState::Skipped,
        (_, Step::Journaled) | (Action::Trash, Step::InfoWritten) => ItemState::Failed,
        // Whether the whole of it was gone by then depends on the order in which it is removed.
        (Action::Purge, _) if first.trash_path.as_ref().unwrap().exists() => ItemState::Failed,
        _ => ItemState::Done,
    };
    assert_eq!(first.state, expected, "{context}: {first:?}");
    assert_eq!(
        first.detail.is_some(),
        expected != ItemState::Done,
        "{context}"
    );
    assert_eq!(second.state, ItemState::Skipped, "{context}");
    let is_partly_removed = action == Action::Purge && expected == ItemState::Failed;
    if !is_partly_removed {
        assert_true_to_disk(&world, &before, &context);
    }

    // And the user can go on: try again, or put back.
    if action == Action::Purge {
        let preview = world.cleaner.preview_purge(&in_trash(&world)).unwrap();
        world.run_with(preview, &|_| {});
        assert_eq!(in_trash(&world), [], "{context}");
    } else {
        let here: Vec<_> = ITEMS
            .into_iter()
            .filter(|item| world.path(item).exists())
            .collect();
        if !here.is_empty() {
            world.run_with(world.preview(&here), &|_| {});
        }
        assert_eq!(in_trash(&world).len(), 2, "{context}");
        world.run_with(restore_of(&world, &in_trash(&world)), &|_| {});
        assert_eq!(trees(&world), before, "{context}");
    }
    assert_true_to_disk(&world, &before, &context);
}

#[test]
fn killed_at_random_moments_nothing_is_lost_or_there_twice() {
    // Four worlds side by side, so that a hundred kills fit into half a minute.
    let started = Instant::now();
    let results: Vec<_> = thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|worker| scope.spawn(move || kill_25_times(worker * 25, started)))
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect()
    });
    let resolved: usize = results.iter().sum();
    assert!(resolved > 0, "no run was ever interrupted");
}

/// Returns how many rows recovery had to close.
fn kill_25_times(first: u32, started: Instant) -> usize {
    let world = World::new();
    let before = trees(&world);
    let mut resolved = 0;
    for round in first..first + 25 {
        // Stops early on a machine that is too slow for all of them, but not before a kill has hit.
        if resolved > 0 && started.elapsed() > Duration::from_secs(25) {
            break;
        }
        let mut child = helper("goes_back_and_forth", &world, &[]);
        wait_for(&mut child, "ready");
        let random = blake3::hash(&round.to_le_bytes()).as_bytes()[0];
        thread::sleep(Duration::from_micros(u64::from(random) * 500));
        if let Some(status) = child.try_wait().unwrap() {
            let output = child.wait_with_output().unwrap();
            panic!(
                "round {round}: the helper ended with {status}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        child.kill().unwrap();
        child.wait().unwrap();
        resolved += world.cleaner.recover().unwrap();
        assert_true_to_disk(&world, &before, &format!("round {round}"));
    }
    resolved
}

// ---- Rows that no crash of a test leaves behind ----

/// A started row for the first item, with `name` for it in the trash. Nothing is moved.
fn started_row(world: &World, action: Action, name: &str, change: fn(&mut NewItem)) -> ItemId {
    let path = world.path(MODULES);
    let cancel = CancelToken::default();
    let mounts = crate::handles::Mounts::read().unwrap();
    let held = crate::checks::hold(&mounts, &path, &cancel).unwrap();
    let mut entry = NewItem {
        origin: None,
        what: "npm packages".to_owned(),
        volume_key: volumes::lasting_key(&path).unwrap(),
        path,
        stays: None,
        inode: held.identity.inode,
        fingerprint: held.fingerprint.lasting,
        allocated_bytes: 0,
    };
    change(&mut entry);
    let mut journal = world.journal();
    let (_, ids) = journal
        .begin_run(action, [0; 32], None, &[entry], 0)
        .unwrap();
    let in_trash = trash(world).join("files").join(name);
    journal
        .set_item_state(ids[0], ItemState::Started, Some(&in_trash), None, 0)
        .unwrap();
    ids[0]
}

fn make_trash(world: &World) {
    for part in ["files", "info"] {
        fs::create_dir_all(trash(world).join(part)).unwrap();
    }
}

fn move_to_trash(world: &World) {
    make_trash(world);
    fs::rename(world.path(MODULES), trash(world).join("files/node_modules")).unwrap();
}

#[test]
fn an_item_that_is_at_neither_place_is_lost() {
    for action in [Action::Trash, Action::Restore, Action::Purge] {
        let world = World::new();
        make_trash(&world);
        let id = started_row(&world, action, "node_modules", |_| {});
        // Also with the folder around it gone.
        fs::rename(world.path("data/web-app"), world.path("data/other")).unwrap();
        assert_eq!(world.cleaner.recover().unwrap(), 1);
        let row = row(&world, id);
        let expected = if action == Action::Purge {
            ItemState::Done
        } else {
            ItemState::Lost
        };
        assert_eq!(row.state, expected, "{action:?}");
        assert_eq!(row.detail.is_some(), expected == ItemState::Lost);
    }
}

#[test]
fn what_cannot_be_looked_at_proves_nothing_and_holds_up_nothing() {
    type Hide = (&'static str, fn(&World), fn(&mut NewItem));
    let cases: [Hide; 3] = [
        (
            "its volume is not there",
            |world| {
                fs::rename(world.path(MODULES), world.path("data/away")).unwrap();
            },
            |entry| entry.volume_key = "uuid:not-mounted".to_owned(),
        ),
        (
            "a symlink is on the way",
            |world| {
                fs::rename(world.path("data/web-app"), world.path("data/moved")).unwrap();
                symlink("moved", world.path("data/web-app")).unwrap();
            },
            |_| {},
        ),
        (
            "the folder around it is closed",
            |world| {
                let closed = fs::Permissions::from_mode(0o000);
                fs::set_permissions(world.path("data/web-app"), closed).unwrap();
            },
            |_| {},
        ),
    ];
    for (what, hide, change) in cases {
        let world = World::new();
        make_trash(&world);
        let id = started_row(&world, Action::Trash, "node_modules", change);
        hide(&world);
        assert_eq!(world.cleaner.recover().unwrap(), 0, "{what}");
        assert_eq!(row(&world, id).state, ItemState::Started, "{what}");
        // Other items can still be cleaned up.
        let report = world.run(world.preview(&[MORE_MODULES]));
        assert_eq!(report.items[0].state, ItemState::Done, "{what}: {report:?}");
        if what == "the folder around it is closed" {
            let open = fs::Permissions::from_mode(0o755);
            fs::set_permissions(world.path("data/web-app"), open).unwrap();
            assert_eq!(world.cleaner.recover().unwrap(), 1, "{what}");
            assert_eq!(row(&world, id).state, ItemState::Failed, "{what}");
        }
    }
}

#[test]
fn an_item_in_the_trash_that_is_not_as_it_was_or_not_listed_is_said_to_be_so() {
    type Case = (&'static str, fn(&World), &'static str);
    let cases: [Case; 2] = [
        (
            "changed",
            |world| {
                world.write("home/.local/share/Trash/files/node_modules/new.js", b"1");
            },
            "not exactly as it was",
        ),
        ("not listed", |_| {}, "does not list it"),
    ];
    for (what, change, words) in cases {
        let world = World::new();
        let id = started_row(&world, Action::Trash, "node_modules", |_| {});
        move_to_trash(&world);
        change(&world);
        assert_eq!(world.cleaner.recover().unwrap(), 1, "{what}");
        let row = row(&world, id);
        assert_eq!(row.state, ItemState::Done, "{what}");
        assert!(row.detail.unwrap().contains(words), "{what}");
    }
}

#[test]
fn only_our_own_info_file_without_an_item_is_removed() {
    let world = World::new();
    let path = world.path(MODULES).display().to_string();
    let ours = format!("[Trash Info]\nPath={path}\nDeletionDate=2001-02-03T04:05:06\n");
    let others = "[Trash Info]\nPath=/data/other\nDeletionDate=2001-02-03T04:05:06\n".to_owned();
    // The text of the info file, whether something is under its name, and whether it stays.
    let cases = [
        (ours.clone(), false, false),
        (others, false, true),
        (ours, true, true),
        (String::new(), false, true),
    ];
    for (text, has_item, stays) in cases {
        let world_of_case = World::new();
        let world = &world_of_case;
        let text = text.replace(&path, &world.path(MODULES).display().to_string());
        make_trash(world);
        started_row(world, Action::Trash, "node_modules", |_| {});
        let info = trash(world).join("info/node_modules.trashinfo");
        fs::write(&info, &text).unwrap();
        if has_item {
            world.write("home/.local/share/Trash/files/node_modules", b"mine");
        }
        assert_eq!(world.cleaner.recover().unwrap(), 1);
        assert_eq!(info.exists(), stays, "{text:?}, {has_item}");
        assert!(world.path(MODULES).exists());
    }
}

#[test]
fn a_journal_that_cannot_be_written_stops_the_run_before_anything_is_touched() {
    let world = World::new();
    let before = trees(&world);
    let preview = world.preview(&ITEMS);
    let code = preview.describe().code;
    let approved = preview.approve(&code).unwrap();
    drop(world.journal());
    let read_only = |mode| {
        fs::set_permissions(world.database(), fs::Permissions::from_mode(mode)).unwrap();
    };
    read_only(0o400);
    let run = world.cleaner.run(approved, &CancelToken::default(), |_| {});
    read_only(0o600);
    assert!(matches!(run, Err(CleanupError::Journal(_))), "{run:?}");
    assert_eq!(trees(&world), before);
    assert!(!trash(&world).exists());
}

#[test]
fn what_was_not_started_counts_as_skipped() {
    use ItemState::{Done, Failed, Skipped};
    let world = World::new();
    let started = started_row(&world, Action::Trash, "node_modules", |_| {});
    let mut journal = world.journal();
    let entry = row(&world, started).entry;
    let (_, ids) = journal
        .begin_run(Action::Trash, [0; 32], None, &[entry], 0)
        .unwrap();
    let approved = ids[0];
    for (id, outcome, expected) in [
        (approved, Failed, Skipped),
        (approved, Skipped, Skipped),
        (started, Skipped, Skipped),
        (started, Failed, Failed),
        (started, Done, Done),
    ] {
        let state = crate::run::fits_the_journal(&journal, id, outcome);
        assert_eq!(state, expected, "{id:?} {outcome:?}");
    }
}

// ---- The lock ----

/// Another test can start a process at any moment, which holds a copy of every open file until it runs
/// its program. So a lock that was just let go can seem taken for an instant.
fn take_soon(database: &Path) -> Result<lock::Lock, CleanupError> {
    let started = Instant::now();
    loop {
        match lock::take(database) {
            Err(CleanupError::Busy) if started.elapsed() < Duration::from_secs(2) => {
                thread::sleep(Duration::from_millis(5));
            }
            taken => return taken,
        }
    }
}

#[test]
fn a_second_thread_cannot_take_the_lock() {
    let world = World::new();
    let database = world.path("new/folder/reclaimfs.db");
    let held = take_soon(&database).unwrap();
    let second = thread::scope(|scope| scope.spawn(|| lock::take(&database)).join().unwrap());
    assert!(matches!(second, Err(CleanupError::Busy)), "{second:?}");
    drop(held);
    take_soon(&database).unwrap();
    // The file stays, and its being there means nothing.
    let file = database.with_file_name("cleanup.lock");
    assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
    take_soon(&database).unwrap();
}

#[test]
fn a_second_process_cannot_take_the_lock_until_the_first_one_is_gone() {
    let world = World::new();
    let mut child = helper("holds_the_lock", &world, &[]);
    wait_for(&mut child, "locked");
    let second = lock::take(world.database());
    assert!(matches!(second, Err(CleanupError::Busy)), "{second:?}");
    assert!(matches!(world.cleaner.recover(), Err(CleanupError::Busy)));
    child.kill().unwrap();
    child.wait().unwrap();
    take_soon(world.database()).unwrap();
}

// ---- What a review of the crate found ----

#[test]
fn what_changed_between_a_crash_and_the_recovery_is_not_removed() {
    let world = World::new();
    world.run(world.preview(&ITEMS));
    let mut child = helper(
        "ends_at_a_step",
        &world,
        &[(ACTION, "Purge".to_owned()), (STEP, "Moved".to_owned())],
    );
    child.wait().unwrap();
    let open: Vec<_> = rows(&world)
        .into_iter()
        .filter(|row| row.state == ItemState::Started)
        .collect();
    let [open] = &open[..] else {
        panic!("{open:?}");
    };
    let letter = open.trash_path.clone().unwrap().join("letter.txt");
    fs::write(&letter, "mine").unwrap();

    assert!(world.cleaner.recover().unwrap() > 0);
    let preview = world
        .cleaner
        .preview_purge(&[open.entry.origin.unwrap()])
        .unwrap()
        .describe();
    assert_eq!(preview.items, [], "{preview:?}");
    let reason = &preview.left_out[0].reasons[0];
    assert!(reason.contains("letter.txt"), "{reason}");
    fs::remove_file(letter).unwrap();
    let preview = world
        .cleaner
        .preview_purge(&[open.entry.origin.unwrap()])
        .unwrap();
    assert_eq!(world.run(preview).items[0].state, ItemState::Done);
}

#[test]
fn a_file_that_is_still_at_its_place_is_not_said_to_be_in_the_trash() {
    let world = World::new();
    world.write("data/one.bin", b"same");
    fs::hard_link(world.path("data/one.bin"), world.path("data/two.bin")).unwrap();
    // The first name went to the trash. The second one was next, under the same name there.
    make_trash(&world);
    fs::rename(
        world.path("data/one.bin"),
        trash(&world).join("files/x.bin"),
    )
    .unwrap();
    let mounts = crate::handles::Mounts::read().unwrap();
    let path = world.path("data/two.bin");
    let held = crate::checks::hold(&mounts, &path, &CancelToken::default()).unwrap();
    let entry = NewItem {
        origin: None,
        what: "Duplicate file".to_owned(),
        volume_key: volumes::lasting_key(&path).unwrap(),
        path: path.clone(),
        stays: Some(world.path("data/stays.bin")),
        inode: held.identity.inode,
        fingerprint: held.fingerprint.lasting,
        allocated_bytes: 0,
    };
    let mut journal = world.journal();
    let (_, ids) = journal
        .begin_run(Action::Trash, [0; 32], None, &[entry], 0)
        .unwrap();
    let in_trash = trash(&world).join("files/x.bin");
    journal
        .set_item_state(ids[0], ItemState::Started, Some(&in_trash), None, 0)
        .unwrap();
    drop(journal);

    assert_eq!(world.cleaner.recover().unwrap(), 1);
    assert!(path.exists());
    assert_ne!(row(&world, ids[0]).state, ItemState::Done);
}

/// Ends the process after the first file of a removal, and returns the open row.
fn stopped_purge(world: &World) -> Item {
    world.run(world.preview(&ITEMS));
    let mut child = helper(
        "ends_at_a_step",
        world,
        &[(ACTION, "Purge".to_owned()), (STEP, "Moved".to_owned())],
    );
    child.wait().unwrap();
    let mut open = rows(world);
    open.retain(|row| row.state == ItemState::Started);
    assert_eq!(open.len(), 1, "{open:?}");
    open.remove(0)
}

#[test]
fn what_was_put_back_by_hand_after_a_crash_is_not_said_to_be_removed() {
    let world = World::new();
    let open = stopped_purge(&world);
    // The user takes back what is left, with the file manager.
    fs::rename(open.trash_path.unwrap(), &open.entry.path).unwrap();
    assert!(world.cleaner.recover().unwrap() > 0);
    assert_ne!(row(&world, open.id).state, ItemState::Done);
}

#[test]
fn the_note_about_the_contents_goes_with_the_item() {
    let world = World::new();
    let open = stopped_purge(&world);
    let origin = open.entry.origin.unwrap();
    assert!(world.journal().contents(origin).unwrap().is_some());
    fs::remove_dir_all(open.trash_path.unwrap()).unwrap();
    assert!(world.cleaner.recover().unwrap() > 0);
    assert_eq!(row(&world, open.id).state, ItemState::Done);
    assert_eq!(world.journal().contents(origin).unwrap(), None);
}

#[test]
fn a_place_that_cannot_be_looked_at_keeps_a_removal_open() {
    let world = World::new();
    let open = stopped_purge(&world);
    fs::remove_dir_all(open.trash_path.unwrap()).unwrap();
    // The folder that it was in is a symlink now, so nobody can say whether the rest is there again.
    let around = open.entry.path.parent().unwrap();
    let moved = world.path("data/moved");
    fs::rename(around, &moved).unwrap();
    symlink(&moved, around).unwrap();
    world.cleaner.recover().unwrap();
    assert_eq!(row(&world, open.id).state, ItemState::Started);
    fs::remove_file(around).unwrap();
    fs::rename(&moved, around).unwrap();
    assert_eq!(world.cleaner.recover().unwrap(), 1);
    assert_eq!(row(&world, open.id).state, ItemState::Done);
}

#[test]
fn a_new_folder_at_the_old_place_is_not_what_was_left() {
    let world = World::new();
    let open = stopped_purge(&world);
    fs::remove_dir_all(open.trash_path.clone().unwrap()).unwrap();
    // The packages are installed again. ext4 soon gives a free number to a new folder.
    let path = &open.entry.path;
    for number in 0..5_000 {
        fs::create_dir(path).unwrap();
        if fs::metadata(path).unwrap().ino() == open.entry.inode {
            break;
        }
        fs::rename(path, world.path(&format!("data/{number}"))).unwrap();
    }
    if !path.exists() {
        return;
    }
    fs::write(path.join("new.js"), "1").unwrap();
    assert!(world.cleaner.recover().unwrap() > 0);
    assert_eq!(row(&world, open.id).state, ItemState::Done);
}

#[test]
fn a_crash_before_the_first_file_removed_nothing() {
    let world = World::new();
    world.run(world.preview(&ITEMS));
    let mut child = helper(
        "ends_at_a_step",
        &world,
        &[(ACTION, "Purge".to_owned()), (STEP, "Journaled".to_owned())],
    );
    child.wait().unwrap();
    let history = world.cleaner.history().unwrap();
    let found: Vec<_> = history.items.iter().map(|item| item.whereabouts).collect();
    assert_eq!(found, [crate::Whereabouts::InTrash; 2]);
}
