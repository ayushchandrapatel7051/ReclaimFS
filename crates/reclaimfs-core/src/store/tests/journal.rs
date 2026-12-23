use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

use super::snapshots::{save, series, small_tree};
use super::{Directory, Store, raw};
use crate::store::journal::{Action, Item, ItemId, ItemState, NewItem, Run};

const NOW: i64 = 1_700_000_000;

/// The largest size that the database can hold as it is.
const HUGE: u64 = i64::MAX.cast_unsigned();

fn path(bytes: &[u8]) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(bytes))
}

fn item(name: &str) -> NewItem {
    NewItem {
        origin: None,
        what: "npm packages".to_owned(),
        path: PathBuf::from("/data").join(name),
        stays: None,
        volume_key: "uuid:0".to_owned(),
        inode: 7,
        fingerprint: [1; 32],
        allocated_bytes: 4096,
    }
}

fn begin(store: &mut Store, names: &[&str]) -> Vec<ItemId> {
    let items: Vec<_> = names.iter().map(|name| item(name)).collect();
    let (_, ids) = store
        .begin_run(Action::Trash, [2; 32], None, &items, NOW)
        .unwrap();
    ids
}

fn row(store: &Store, id: ItemId) -> Item {
    store.journal_item(id).unwrap().unwrap()
}

#[test]
fn every_field_comes_back_also_paths_that_are_not_text_and_huge_sizes() {
    let directory = Directory::new();
    let mut store = directory.open();
    let first = begin(&mut store, &["web-app"])[0];
    let entry = NewItem {
        origin: Some(first),
        what: "a \"copy\"\nof two lines".to_owned(),
        path: path(b"/data/\xff\xfe/web-app"),
        stays: Some(path(b"/data/ml-lab/\x80")),
        volume_key: "fsid:000000000000002a".to_owned(),
        inode: u64::MAX,
        fingerprint: [255; 32],
        allocated_bytes: HUGE - 1,
    };
    let (run, ids) = store
        .begin_run(
            Action::Purge,
            [9; 32],
            Some(HUGE),
            std::slice::from_ref(&entry),
            NOW + 1,
        )
        .unwrap();
    let trash = path(b"/data/.Trash-1000/files/\xc3");
    store
        .set_item_state(ids[0], ItemState::Started, Some(&trash), None, NOW + 2)
        .unwrap();
    let why = Some("It could not be removed.");
    store
        .set_item_state(ids[0], ItemState::Failed, None, why, NOW + 3)
        .unwrap();
    store.finish_run(run, Some(HUGE - 2), NOW + 4).unwrap();

    let store = directory.open();
    let expected = Item {
        is_from_elsewhere: false,
        id: ids[0],
        run,
        action: Action::Purge,
        state: ItemState::Failed,
        entry,
        trash_path: Some(trash),
        detail: why.map(str::to_owned),
        changed_at: NOW + 3,
    };
    assert_eq!(row(&store, ids[0]), expected);
    assert_eq!(store.journal().unwrap()[1], expected);
    assert_eq!(
        store.runs().unwrap()[0],
        Run {
            id: run,
            action: Action::Purge,
            plan_digest: [9; 32],
            approved_at: NOW + 1,
            finished_at: Some(NOW + 4),
            expected_bytes: Some(HUGE),
            measured_bytes: Some(HUGE - 2),
        }
    );
    // What is unknown stays unknown.
    let earlier = &store.runs().unwrap()[1];
    let unknown = (
        earlier.expected_bytes,
        earlier.measured_bytes,
        earlier.finished_at,
    );
    assert_eq!(unknown, (None, None, None));
}

#[test]
fn items_come_in_the_order_of_the_journal_and_runs_the_last_first() {
    let directory = Directory::new();
    let mut store = directory.open();
    let first = begin(&mut store, &["b", "a"]);
    let second = begin(&mut store, &["c"]);
    let ids: Vec<_> = store.journal().unwrap().iter().map(|row| row.id).collect();
    assert_eq!(ids, [first, second].concat());
    let runs: Vec<_> = store.runs().unwrap().iter().map(|run| run.id.0).collect();
    assert_eq!(runs, [2, 1]);
}

#[test]
fn only_the_allowed_changes_of_state_are_made() {
    use ItemState::{Approved, Done, Failed, Lost, Skipped, Started};
    let allowed = [
        (Approved, Skipped),
        (Approved, Started),
        (Started, Started),
        (Started, Done),
        (Started, Failed),
        (Started, Lost),
        (Started, Skipped),
    ];
    let all = [Approved, Started, Done, Skipped, Failed, Lost];
    // How an approved row gets there.
    let way = |state| match state {
        Approved => vec![],
        Started | Skipped => vec![state],
        _ => vec![Started, state],
    };
    let directory = Directory::new();
    let mut store = directory.open();
    for from in all {
        for to in all {
            let id = begin(&mut store, &["web-app"])[0];
            for (step, state) in way(from).into_iter().enumerate() {
                let name = path(format!("/trash/{step}").as_bytes());
                store
                    .set_item_state(id, state, Some(&name), None, NOW)
                    .unwrap();
            }
            let before = row(&store, id);
            let other = path(b"/trash/other");
            let done = store.set_item_state(id, to, Some(&other), Some("Why."), NOW + 1);
            assert_eq!(
                done.is_ok(),
                allowed.contains(&(from, to)),
                "{from:?} to {to:?}: {done:?}"
            );
            if done.is_err() {
                assert_eq!(row(&store, id), before, "{from:?} to {to:?}");
            }
        }
    }
    assert!(
        store
            .set_item_state(ItemId(9999), Skipped, None, None, NOW)
            .is_err()
    );
}

#[test]
fn a_second_start_needs_another_name_in_the_trash() {
    let directory = Directory::new();
    let mut store = directory.open();
    let id = begin(&mut store, &["web-app"])[0];
    let mut start = |name: Option<&str>| {
        let name = name.map(PathBuf::from);
        store.set_item_state(id, ItemState::Started, name.as_deref(), None, NOW)
    };
    start(Some("/trash/web-app")).unwrap();
    assert!(start(Some("/trash/web-app")).is_err());
    assert!(start(None).is_err());
    start(Some("/trash/web-app.2")).unwrap();
}

#[test]
fn what_was_in_an_item_is_noted_replaced_and_forgotten() {
    let directory = Directory::new();
    let mut store = directory.open();
    let ids = begin(&mut store, &["web-app", "ml-lab"]);
    assert_eq!(store.contents(ids[0]).unwrap(), None);
    store.remember_contents(ids[0], &[1; 16]).unwrap();
    store.remember_contents(ids[0], &[2; 8]).unwrap();
    store.remember_contents(ids[1], &[]).unwrap();
    drop(store);
    let mut store = directory.open();
    assert_eq!(store.contents(ids[0]).unwrap(), Some(vec![2; 8]));
    assert_eq!(store.contents(ids[1]).unwrap(), Some(Vec::new()));
    store.forget_contents(ids[0]).unwrap();
    assert_eq!(store.contents(ids[0]).unwrap(), None);
    assert_eq!(store.contents(ids[1]).unwrap(), Some(Vec::new()));
    // Without its item, a note would say nothing.
    assert!(store.remember_contents(ItemId(99), &[]).is_err());
}

#[test]
fn every_write_of_the_journal_waits_for_the_disk() {
    let directory = Directory::new();
    let mut store = directory.open();
    let normal = |store: &Store| {
        store
            .connection
            .pragma_update(None, "synchronous", "NORMAL")
            .unwrap();
    };
    // 2 is FULL.
    let is_full = |store: &Store| {
        let mode: i64 = store
            .connection
            .pragma_query_value(None, "synchronous", |row| row.get(0))
            .unwrap();
        mode == 2
    };
    normal(&store);
    let (run, ids) = store
        .begin_run(Action::Trash, [2; 32], None, &[item("a")], NOW)
        .unwrap();
    assert!(is_full(&store), "begin_run");
    normal(&store);
    store
        .set_item_state(ids[0], ItemState::Skipped, None, None, NOW)
        .unwrap();
    assert!(is_full(&store), "set_item_state");
    normal(&store);
    store.finish_run(run, None, NOW).unwrap();
    assert!(is_full(&store), "finish_run");
}

#[test]
fn on_a_full_disk_no_run_begins() {
    let directory = Directory::new();
    let mut store = directory.open();
    let pages: i64 = store
        .connection
        .pragma_query_value(None, "page_count", |row| row.get(0))
        .unwrap();
    // As if not one more page could be written.
    store
        .connection
        .pragma_update_and_check(None, "max_page_count", pages, |_| Ok(()))
        .unwrap();
    let items = vec![item(&"long".repeat(200)); 100];
    let begun = store.begin_run(Action::Trash, [2; 32], None, &items, NOW);
    let error = begun.unwrap_err().to_string();
    assert!(error.contains("full"), "{error}");
    let other = directory.open();
    assert_eq!(other.journal().unwrap(), []);
    assert_eq!(other.runs().unwrap(), []);
}

#[test]
fn two_connections_see_and_respect_each_other() {
    let directory = Directory::new();
    let (mut first, mut second) = (directory.open(), directory.open());
    let id = begin(&mut first, &["web-app"])[0];
    assert_eq!(row(&second, id).state, ItemState::Approved);
    second
        .set_item_state(id, ItemState::Skipped, None, None, NOW)
        .unwrap();
    let late = first.set_item_state(id, ItemState::Started, None, None, NOW);
    assert!(late.is_err());
    assert_eq!(row(&first, id).state, ItemState::Skipped);
}

#[test]
fn removing_earlier_scans_leaves_the_journal_alone() {
    let directory = Directory::new();
    let mut store = directory.open();
    let data = series("/data");
    let snapshot = save(&mut store, &data, NOW, &small_tree());
    begin(&mut store, &["web-app"]);
    let before = (store.runs().unwrap(), store.journal().unwrap());
    // Thins out the first one as well, much later.
    save(&mut store, &data, NOW + 500 * 24 * 60 * 60, &small_tree());
    store.remove_snapshot(snapshot).unwrap();
    for record in store.snapshots(None).unwrap() {
        store.remove_snapshot(record.id).unwrap();
    }
    store.remove_unused(i64::MAX).unwrap();
    assert_eq!((store.runs().unwrap(), store.journal().unwrap()), before);
}

/// The files of a database as a crash in the middle of a write leaves them, before the database is in
/// WAL mode: changed in part, with a rollback journal next to it.
fn interrupted(directory: &Directory, application_id: Option<i64>) -> Directory {
    drop(directory.open());
    let writer = raw(&directory.database());
    if let Some(id) = application_id {
        writer.pragma_update(None, "application_id", id).unwrap();
    }
    writer
        .pragma_update_and_check(None, "journal_mode", "DELETE", |_| Ok(()))
        .unwrap();
    in_the_middle_of_a_change(directory, &writer)
}

/// Copies the files of a database while a change of it is only in part in the file.
#[expect(
    clippy::disallowed_methods,
    reason = "copies files in the directory of this test"
)]
fn in_the_middle_of_a_change(directory: &Directory, writer: &rusqlite::Connection) -> Directory {
    // So small a cache that the change reaches the file before it is committed.
    writer
        .execute_batch(
            "PRAGMA cache_size = 1; BEGIN; CREATE TABLE filler (bytes BLOB);
             INSERT INTO filler VALUES (zeroblob(100000));",
        )
        .unwrap();
    let after_the_crash = Directory::new();
    fs::create_dir(after_the_crash.0.join("data")).unwrap();
    for name in directory.names() {
        let from = directory.database().with_file_name(&name);
        fs::copy(from, after_the_crash.database().with_file_name(&name)).unwrap();
    }
    assert!(
        after_the_crash
            .names()
            .contains(&"reclaimfs.db-journal".to_owned())
    );
    after_the_crash
}

#[test]
fn a_crash_while_the_database_was_made_does_not_lock_it_for_good() {
    let directory = Directory::new();
    let after_the_crash = interrupted(&directory, None);
    let mut store = after_the_crash.open();
    begin(&mut store, &["web-app"]);
}

#[test]
fn a_new_database_is_marked_by_its_first_change() {
    let directory = Directory::new();
    fs::create_dir(directory.0.join("data")).unwrap();
    let connection = raw(&directory.database());
    crate::store::database::mark_as_ours(&connection).unwrap();
    // The header of SQLite counts the changes at 24 and has the mark at 68.
    let bytes = fs::read(directory.database()).unwrap();
    assert_eq!(bytes[24..28], 1_u32.to_be_bytes());
    assert_eq!(bytes[68..72], 1_380_340_529_u32.to_be_bytes());
}

#[test]
fn a_crash_during_the_very_first_change_does_not_lock_it_for_good() {
    let directory = Directory::new();
    fs::create_dir(directory.0.join("data")).unwrap();
    let writer = raw(&directory.database());
    let after_the_crash = in_the_middle_of_a_change(&directory, &writer);
    // Nothing in the file says yet whose it is.
    let bytes = fs::read(after_the_crash.database()).unwrap();
    assert_ne!(bytes[68..72], 1_380_340_529_u32.to_be_bytes());
    let mut store = after_the_crash.open();
    begin(&mut store, &["web-app"]);
}

#[test]
fn an_interrupted_database_of_another_program_is_not_touched() {
    let directory = Directory::new();
    let after_the_crash = interrupted(&directory, Some(1));
    let before = fs::read(after_the_crash.database()).unwrap();
    assert!(Store::open(&after_the_crash.database()).is_err());
    assert_eq!(fs::read(after_the_crash.database()).unwrap(), before);
}
