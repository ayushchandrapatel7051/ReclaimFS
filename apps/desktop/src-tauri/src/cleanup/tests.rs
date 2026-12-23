use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use reclaimfs_cleanup::ItemResult;
use reclaimfs_core::detect::Places;
use reclaimfs_core::settings::SettingsFile;
use reclaimfs_core::store::Store;
use reclaimfs_core::store::journal::{Action, ItemState, NewItem};

use super::*;
use crate::settings::UserSettings;

const TIMEOUT: Duration = Duration::from_secs(30);

/// Two projects with packages, a trash and a journal, all in a directory of their own. It is next to
/// the test program and not in `/tmp`, which often has no lasting inode numbers.
struct World {
    root: PathBuf,
    scans: Scans,
    cleanups: Cleanups,
    folder: usize,
}

impl World {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "desktop-cleanup-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        );
        let program = std::env::current_exe().unwrap();
        let root = program.parent().unwrap().parent().unwrap().join(name);
        fs::create_dir(&root).unwrap();
        let root = fs::canonicalize(root).unwrap();
        fs::create_dir_all(root.join(".local/share/reclaimfs")).unwrap();
        for project in ["web-app", "cli-tool"] {
            for (file, text) in [
                (
                    "package.json",
                    r#"{"name": "a", "dependencies": {"b": "1.0.0"}}"#,
                ),
                (
                    "package-lock.json",
                    r#"{"lockfileVersion": 3, "packages": {}}"#,
                ),
                (
                    "node_modules/.package-lock.json",
                    r#"{"packages": {"node_modules/b": {}}}"#,
                ),
                (
                    "node_modules/b/package.json",
                    r#"{"name": "b", "version": "1.0.0"}"#,
                ),
            ] {
                let path = root.join("data").join(project).join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                File::create_new(path)
                    .unwrap()
                    .write_all(text.as_bytes())
                    .unwrap();
            }
        }
        // The home directory is around everything, so that the repository around the tests does not
        // count.
        let places = Places {
            home: Some(root.clone()),
            ..Places::default()
        };
        let database = root.join(".local/share/reclaimfs/reclaimfs.db");
        let settings = UserSettings::new(SettingsFile::new(&root.join(".config"), None));
        let scans = Scans::new(settings, Some(database.clone())).in_places(places.clone());
        let cleaner = Cleaner::new(None, places, database, root.join(".local/share"));
        let folder = scans.add_root(root.join("data")).id;
        Self {
            cleanups: Cleanups::new(Ok(cleaner)),
            root,
            scans,
            folder,
        }
    }

    fn database(&self) -> PathBuf {
        self.root.join(".local/share/reclaimfs/reclaimfs.db")
    }

    /// Scans the folder as the command does, and returns the id of the scan.
    fn scan(&self) -> u64 {
        let (sender, events) = mpsc::channel();
        let emit = self
            .cleanups
            .watching(self.scans.clone(), move |event| sender.send(event).is_ok());
        self.scans.start(self.folder, emit).unwrap();
        loop {
            match events.recv_timeout(TIMEOUT).unwrap() {
                ScanEvent::Progress(_) => {}
                ScanEvent::Finished { scan_id, .. } => return scan_id,
                other => panic!("expected a report, got {other:?}"),
            }
        }
    }

    /// The packages of both projects.
    fn packages(&self, scan_id: u64) -> Vec<Choice> {
        let analysis = self.scans.analysis(scan_id).unwrap().analysis;
        let choices: Vec<_> = analysis
            .findings
            .iter()
            .filter(|finding| finding.path.ends_with("node_modules"))
            .map(|finding| Choice::Finding(finding.id))
            .collect();
        assert_eq!(choices.len(), 2, "{analysis:?}");
        choices
    }

    fn preview(&self, scan_id: u64) -> CleanupPreview {
        let choices = self.packages(scan_id);
        let preview = self
            .cleanups
            .preview(&self.scans, scan_id, &choices)
            .unwrap();
        assert_eq!(preview.items.len(), 2, "{preview:?}");
        preview
    }

    fn run(&self, code: &str) -> Result<Receiver<CleanupEvent>, CommandError> {
        let (sender, events) = mpsc::channel();
        self.cleanups.run(&self.scans, code, move |event| {
            sender.send(event).unwrap();
        })?;
        Ok(events)
    }

    /// How many of the two folders with packages are where they were.
    fn left(&self) -> usize {
        ["web-app", "cli-tool"]
            .iter()
            .filter(|project| {
                let path = self.root.join("data").join(project).join("node_modules");
                path.exists()
            })
            .count()
    }
}

impl Drop for World {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the directory that this test created"
    )]
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn finished(events: &Receiver<CleanupEvent>) -> Vec<ItemResult> {
    loop {
        match events.recv_timeout(TIMEOUT).unwrap() {
            CleanupEvent::Progress(_) => {}
            CleanupEvent::Finished { report } => return report.items,
            CleanupEvent::Failed { error } => panic!("{error:?}"),
        }
    }
}

/// A run that waits before its first item until it is released.
struct Held {
    release: Sender<()>,
    events: Receiver<CleanupEvent>,
}

impl Held {
    fn start(world: &World, code: &str) -> Self {
        let (release, released) = mpsc::channel();
        let (sender, events) = mpsc::channel();
        let mut first = true;
        world
            .cleanups
            .run(&world.scans, code, move |event| {
                sender.send(event).unwrap();
                if std::mem::take(&mut first) {
                    released.recv_timeout(TIMEOUT).unwrap();
                }
            })
            .unwrap();
        let started = events.recv_timeout(TIMEOUT).unwrap();
        assert!(matches!(started, CleanupEvent::Progress(_)), "{started:?}");
        Self { release, events }
    }

    fn finish(self) -> Vec<ItemResult> {
        self.release.send(()).unwrap();
        finished(&self.events)
    }
}

#[test]
fn a_preview_cannot_be_approved_after_the_folder_was_scanned_again() {
    let world = World::new();
    let code = world.preview(world.scan()).code;
    // Without `watching`, as if the scan had finished a moment before the approval.
    let (sender, events) = mpsc::channel();
    world
        .scans
        .start(world.folder, move |event| sender.send(event).is_ok())
        .unwrap();
    while events.recv_timeout(TIMEOUT).is_ok() {}

    let error = world.run(&code).unwrap_err();

    assert_eq!(error.code, ErrorCode::PreviewOutdated);
    assert_eq!(world.left(), 2);
}

#[test]
fn a_finished_scan_drops_a_waiting_preview_of_the_result_before_it() {
    let world = World::new();
    world.preview(world.scan());

    world.scan();

    assert!(world.cleanups.lock().pending.is_none());
}

#[test]
fn a_finished_scan_keeps_a_preview_that_has_no_scan() {
    let world = World::new();
    let code = world.preview(world.scan()).code;
    let moved = finished(&world.run(&code).unwrap());
    let restore = world
        .cleanups
        .preview_restore(&[moved[0].item], false, false)
        .unwrap();

    world.scan();

    assert_eq!(finished(&world.run(&restore.code).unwrap()).len(), 1);
}

#[test]
fn a_preview_that_a_newer_scan_overtook_is_not_kept() {
    let world = World::new();
    let id = world.scan();
    let choices = world.packages(id);

    let error = world
        .cleanups
        .make_preview(Some((&world.scans, id)), |cleaner, cancel| {
            let preview = cleaner.preview(world.scans.plan(id, &choices)?, cancel)?;
            world.scan();
            Ok(preview)
        })
        .unwrap_err();

    assert_eq!(error.code, ErrorCode::PreviewOutdated);
    assert!(world.cleanups.lock().pending.is_none());
}

#[test]
fn a_newer_preview_stops_the_one_that_is_being_made_and_takes_its_place() {
    let world = World::new();
    let id = world.scan();
    let choices = world.packages(id);
    let mut newer = None;

    let error = world
        .cleanups
        .make_preview(Some((&world.scans, id)), |cleaner, cancel| {
            let plan = world.scans.plan(id, &choices)?;
            newer = Some(world.preview(id));
            assert!(cancel.is_cancelled());
            Ok(cleaner.preview(plan, cancel)?)
        })
        .unwrap_err();

    assert_eq!(error.code, ErrorCode::PreviewOutdated);
    assert_eq!(finished(&world.run(&newer.unwrap().code).unwrap()).len(), 2);
}

#[test]
fn cancelling_stops_a_preview_that_is_being_made() {
    let world = World::new();
    let id = world.scan();
    let choices = world.packages(id);

    let error = world
        .cleanups
        .make_preview(Some((&world.scans, id)), |cleaner, cancel| {
            let preview = cleaner.preview(world.scans.plan(id, &choices)?, cancel)?;
            // Too late for the core to notice, but it must not wait for an approval.
            world.cleanups.cancel();
            Ok(preview)
        })
        .unwrap_err();

    assert_eq!(error.code, ErrorCode::PreviewOutdated);
    assert!(world.cleanups.lock().pending.is_none());
}

#[test]
fn a_preview_cannot_be_approved_after_it_was_cancelled() {
    let world = World::new();
    let code = world.preview(world.scan()).code;

    world.cleanups.cancel();

    let error = world.run(&code).unwrap_err();
    assert_eq!(error.code, ErrorCode::PreviewOutdated);
    assert_eq!(world.left(), 2);
}

#[test]
fn a_second_run_is_refused_while_one_is_under_way_but_a_preview_is_not() {
    let world = World::new();
    let id = world.scan();
    let code = world.preview(id).code;
    let running = Held::start(&world, &code);

    let next = world.preview(id);
    let error = world.run(&next.code).unwrap_err();

    assert_eq!(error.code, ErrorCode::CleanupRunning);
    assert_eq!(running.finish().len(), 2);
}

#[test]
fn closing_stops_the_run_and_waits_until_it_has_ended() {
    let world = World::new();
    let id = world.scan();
    let code = world.preview(id).code;
    let running = Held::start(&world, &code);

    assert!(world.cleanups.stop_for_exit());
    assert!(!world.cleanups.wait_until_idle(Duration::from_millis(50)));
    let items = running.finish();

    assert!(world.cleanups.wait_until_idle(TIMEOUT));
    // The first item was not touched yet, so it can still be left as it is.
    let states: Vec<_> = items.iter().map(|item| item.state).collect();
    assert_eq!(states, [ItemState::Skipped; 2], "{items:?}");
    assert_eq!(world.left(), 2);
}

#[test]
fn nothing_starts_once_the_application_is_closing() {
    let world = World::new();
    let id = world.scan();

    assert!(!world.cleanups.stop_for_exit());
    let code = world.preview(id).code;
    let error = world.run(&code).unwrap_err();

    assert_eq!(error.code, ErrorCode::CleanupFailed);
    assert_eq!(world.left(), 2);
}

#[test]
fn a_preview_of_what_was_moved_says_that_it_is_not_there() {
    let world = World::new();
    let id = world.scan();
    let code = world.preview(id).code;
    finished(&world.run(&code).unwrap());

    // The result of the scan still lists both.
    let again = world
        .cleanups
        .preview(&world.scans, id, &world.packages(id))
        .unwrap();

    assert!(again.items.is_empty(), "{again:?}");
    let reasons: Vec<_> = again
        .left_out
        .iter()
        .map(|item| &item.reasons[..])
        .collect();
    assert_eq!(reasons, [["It is not there any more."]; 2]);
}

#[test]
fn recovering_at_the_start_makes_no_database() {
    let world = World::new();

    world.cleanups.recover(&world.database());

    assert!(!world.database().exists());
}

#[test]
fn recovering_at_the_start_closes_what_an_interrupted_run_left_open() {
    let world = World::new();
    let entry = NewItem {
        origin: None,
        what: "npm packages".to_owned(),
        path: world.root.join("data/web-app/node_modules"),
        stays: None,
        volume_key: "volume".to_owned(),
        inode: 1,
        fingerprint: [0; 32],
        allocated_bytes: 4096,
    };
    let mut journal = Store::open(&world.database()).unwrap();
    journal
        .begin_run(Action::Trash, [0; 32], None, &[entry], 0)
        .unwrap();

    world.cleanups.recover(&world.database());

    let states: Vec<_> = journal
        .journal()
        .unwrap()
        .iter()
        .map(|item| item.state)
        .collect();
    assert_eq!(states, [ItemState::Skipped]);
}
