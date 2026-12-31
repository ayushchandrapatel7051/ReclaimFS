//! Desktop application for `ReclaimFS`.
//!
//! A thin layer: every command calls into `reclaimfs-core` and returns what it says.

#[cfg(test)]
mod bindings;
mod cleanup;
mod error;
#[cfg(test)]
mod permissions;
mod renderer;
mod scans;
mod settings;

use std::env;
use std::io::{self, Write};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use reclaimfs_cleanup::{CleanupHistory, CleanupPreview};
use reclaimfs_core::duplicates::DuplicateReport;
use reclaimfs_core::explore::{DirectoryPage, LargeFiles, Sort, Tile};
use reclaimfs_core::plan::Choice;
use reclaimfs_core::portable::{self, PortableError};
use reclaimfs_core::snapshots::SnapshotId;
use reclaimfs_core::store::Store;
use reclaimfs_core::store::journal::ItemId;
use reclaimfs_core::tree::NodeId;
use reclaimfs_core::volumes;
use tauri::ipc::Channel;
use tauri::{App, AppHandle, Manager, RunEvent, State, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use webkit2gtk::{CacheModel, SettingsExt, WebContextExt, WebViewExt};

use crate::cleanup::{CleanupEvent, Cleanups};
use crate::error::{CommandError, ErrorCode};
use crate::scans::{
    AnalysisReport, BrowsePage, ComparisonReport, Drive, DuplicateEvent, History, Listing,
    ScanEvent, ScanRoot, ScannedFolder, Scans,
};
use crate::settings::{SettingsReport, UserSettings};

/// How long closing the window waits for the item that a cleanup is at. After that the process ends
/// anyway, and the journal finds out later what became of the item.
const LONGEST_WAIT_AT_EXIT: Duration = Duration::from_mins(5);

fn main() -> tauri::Result<()> {
    renderer::prepare();
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_target(false)
        .init();

    let portable = portable::folder();
    let database = Store::path_of_current_user();
    let cleanups = Cleanups::of_current_user();
    // So that the history is true before the first cleanup. The window does not wait for it.
    if let Ok(database) = database.as_ref() {
        let (cleanups, database) = (cleanups.clone(), database.clone());
        thread::spawn(move || cleanups.recover(&database));
    }

    let mut context = tauri::generate_context!();
    let web_data = WebData::of(&portable);
    if web_data != WebData::Usual {
        // Made in `setup` instead, because the configuration cannot name this folder.
        for window in &mut context.config_mut().app.windows {
            window.create = false;
        }
    }
    let refused = portable.as_ref().err().map(ToString::to_string);

    let app = tauri::Builder::default()
        // Used from Rust only. No capability lets the web page call the plugin.
        .plugin(tauri_plugin_dialog::init())
        .manage(Scans::new(
            UserSettings::of_current_user(portable),
            // The only error is that there is no home directory.
            database.ok(),
        ))
        .manage(cleanups)
        .invoke_handler(tauri::generate_handler![
            list_volumes,
            browse_volume,
            browse_page,
            close_listing,
            pick_root,
            start_scan,
            cancel_scan,
            get_children,
            find_child,
            get_treemap,
            list_large_files,
            get_analysis,
            find_duplicates,
            cancel_duplicates,
            list_duplicate_groups,
            get_history,
            compare_snapshots,
            pin_snapshot,
            remove_snapshot,
            list_scanned_folders,
            get_settings,
            exclude_folder,
            exclude_name,
            stop_excluding,
            keep_folder,
            stop_keeping,
            save_snapshots,
            preview_cleanup,
            preview_restore,
            preview_purge,
            run_cleanup,
            cancel_cleanup,
            get_cleanup_history
        ])
        .setup(move |app| {
            open_windows(app, &web_data)?;
            configure_views(app)?;
            if let Some(refused) = refused {
                // Nothing is left to do when stderr is gone.
                let _ = writeln!(io::stderr(), "reclaimfs-desktop: {refused}");
                app.dialog()
                    .message(refused)
                    .title("ReclaimFS")
                    .kind(MessageDialogKind::Error)
                    .show(|_| {});
            }
            Ok(())
        })
        .build(context)?;
    app.run(|app, event| {
        // Without a code it is the user who closes the last window. With one it is `finish_then_exit`.
        if let RunEvent::ExitRequested {
            code: None, api, ..
        } = event
            && finish_then_exit(app)
        {
            api.prevent_exit();
        }
    });
    Ok(())
}

/// One local page owns its own navigation. It needs no browser history cache.
fn configure_views(app: &App) -> tauri::Result<()> {
    for window in app.webview_windows().values() {
        window.with_webview(|webview| {
            let view = webview.inner();
            if let Some(context) = view.context() {
                context.set_cache_model(CacheModel::DocumentViewer);
            }
            if let Some(settings) = view.settings() {
                settings.set_enable_page_cache(false);
            }
        })?;
    }
    Ok(())
}

/// Where the web view keeps its data.
#[derive(Debug, PartialEq, Eq)]
enum WebData {
    /// Where Tauri puts it.
    Usual,
    /// In the portable folder.
    Portable(PathBuf),
    /// In memory only, because the portable folder cannot take it and it must not go anywhere else.
    Nowhere,
}

impl WebData {
    fn of(portable: &Result<Option<PathBuf>, PortableError>) -> Self {
        match portable {
            Ok(None) => Self::Usual,
            Ok(Some(folder)) => portable::web_folder(folder).map_or(Self::Nowhere, Self::Portable),
            Err(_) => Self::Nowhere,
        }
    }
}

/// Makes the windows of the configuration, if Tauri was told not to.
fn open_windows(app: &App, web_data: &WebData) -> tauri::Result<()> {
    if *web_data == WebData::Usual {
        return Ok(());
    }
    for config in &app.config().app.windows {
        let window = WebviewWindowBuilder::from_config(app, config)?;
        let window = match web_data {
            WebData::Portable(folder) => window.data_directory(folder.clone()),
            // Without a folder, Tauri makes its usual one. This one is there already.
            _ => window.incognito(true).data_directory(env::temp_dir()),
        };
        window.build()?;
    }
    Ok(())
}

/// If a cleanup is under way, asks it to stop and ends the process once its current item is finished.
/// The window is gone by then, so nothing keeps the user waiting.
fn finish_then_exit(app: &AppHandle) -> bool {
    let cleanups = app.state::<Cleanups>().inner().clone();
    if !cleanups.stop_for_exit() {
        return false;
    }
    let app = app.clone();
    thread::Builder::new()
        .name("exit".into())
        .spawn(move || {
            cleanups.wait_until_idle(LONGEST_WAIT_AT_EXIT);
            app.exit(0);
        })
        // Without a thread to end it, the process must end now.
        .is_ok()
}

/// Runs off the main thread, because a disk that stopped responding can block the call.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn list_volumes(scans: State<'_, Scans>) -> Result<Vec<Drive>, CommandError> {
    scans.drives(volumes::list()?)
}

#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn browse_volume(
    root_id: usize,
    directory: usize,
    scans: State<'_, Scans>,
) -> Result<Listing, CommandError> {
    scans.browse(root_id, directory)
}

#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn browse_page(
    listing: usize,
    filter: &str,
    hidden: bool,
    offset: usize,
    scans: State<'_, Scans>,
) -> Result<BrowsePage, CommandError> {
    scans.browse_page(listing, filter, hidden, offset)
}

#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn close_listing(listing: usize, scans: State<'_, Scans>) {
    scans.close_listing(listing);
}

/// Lets the user choose a folder. Returns `None` if the dialog was closed.
///
/// Runs off the main thread, which the dialog needs while this call waits for it.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn pick_root(
    window: WebviewWindow,
    scans: State<'_, Scans>,
) -> Result<Option<ScanRoot>, CommandError> {
    let picked = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Choose a folder to scan")
        .blocking_pick_folder();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|error| {
        let message = format!("this folder cannot be scanned: {error}");
        CommandError::new(ErrorCode::RootUnavailable, message)
    })?;
    Ok(Some(scans.add_root(path)))
}

/// Runs off the main thread, because reading the root can block like any other disk access.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn start_scan(
    root_id: usize,
    on_event: Channel<ScanEvent>,
    scans: State<'_, Scans>,
    cleanups: State<'_, Cleanups>,
) -> Result<u64, CommandError> {
    let emit = cleanups.watching(scans.inner().clone(), move |event| {
        on_event.send(event).is_ok()
    });
    scans.start(root_id, emit)
}

#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn cancel_scan(scan_id: u64, scans: State<'_, Scans>) {
    scans.cancel(scan_id);
}

/// Runs off the main thread, because a large result takes a while to go through.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn get_children(
    scan_id: u64,
    directory: NodeId,
    sort: Sort,
    since: Option<SnapshotId>,
    offset: usize,
    limit: usize,
    scans: State<'_, Scans>,
) -> Result<DirectoryPage, CommandError> {
    let since = scans.since(scan_id, since)?;
    scans
        .results()
        .children(scan_id, directory, sort, since.as_ref(), offset, limit)
}

/// Runs off the main thread, because a large result takes a while to go through.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn find_child(
    scan_id: u64,
    directory: NodeId,
    sort: Sort,
    since: Option<SnapshotId>,
    child: NodeId,
    scans: State<'_, Scans>,
) -> Result<Option<usize>, CommandError> {
    let since = scans.since(scan_id, since)?;
    scans
        .results()
        .position(scan_id, directory, sort, since.as_ref(), child)
}

/// Runs off the main thread, because a large result takes a while to go through.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn get_treemap(
    scan_id: u64,
    directory: NodeId,
    since: Option<SnapshotId>,
    scans: State<'_, Scans>,
) -> Result<Vec<Tile>, CommandError> {
    let since = scans.since(scan_id, since)?;
    scans.results().treemap(scan_id, directory, since.as_ref())
}

/// Runs off the main thread, because a large result takes a while to go through.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn list_large_files(
    scan_id: u64,
    min_bytes: u64,
    limit: usize,
    scans: State<'_, Scans>,
) -> Result<LargeFiles, CommandError> {
    scans.results().large_files(scan_id, min_bytes, limit)
}

/// Runs on a thread for blocking work: it reads files, waits for Git and, if the analysis is already
/// running, for that. The threads that answer the other commands stay free.
#[tauri::command]
async fn get_analysis(
    scan_id: u64,
    scans: State<'_, Scans>,
) -> Result<AnalysisReport, CommandError> {
    let scans = scans.inner().clone();
    tauri::async_runtime::spawn_blocking(move || scans.analysis(scan_id))
        .await
        .map_err(|error| {
            let message = format!("the analysis did not finish: {error}");
            CommandError::new(ErrorCode::ScanFailed, message)
        })?
}

/// Starts to look for files with the same content. The search tells through `on_event` how far it is and
/// when it is done.
///
/// Runs off the main thread, so that the window never waits for the result of the scan.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn find_duplicates(
    scan_id: u64,
    min_bytes: u64,
    on_event: Channel<DuplicateEvent>,
    scans: State<'_, Scans>,
) -> Result<(), CommandError> {
    scans.find_duplicates(scan_id, min_bytes, move |event| {
        on_event.send(event).is_ok()
    })
}

#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn cancel_duplicates(scan_id: u64, scans: State<'_, Scans>) {
    scans.cancel_duplicates(scan_id);
}

/// Runs off the main thread, because a large result takes a while to go through.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn list_duplicate_groups(
    scan_id: u64,
    offset: usize,
    limit: usize,
    scans: State<'_, Scans>,
) -> Result<Option<DuplicateReport>, CommandError> {
    scans.duplicate_groups(scan_id, offset, limit)
}

/// Runs on a thread for blocking work, so that the threads that answer the other commands stay free.
async fn with_history(
    scans: State<'_, Scans>,
    work: impl FnOnce(&Scans) -> Result<History, CommandError> + Send + 'static,
) -> Result<History, CommandError> {
    let scans = scans.inner().clone();
    tauri::async_runtime::spawn_blocking(move || work(&scans))
        .await
        .map_err(|error| {
            let message = format!("could not read the earlier scans: {error}");
            CommandError::new(ErrorCode::HistoryUnavailable, message)
        })?
}

/// The scans that a result can be compared with. It waits until the result is saved.
#[tauri::command]
async fn get_history(scan_id: u64, scans: State<'_, Scans>) -> Result<History, CommandError> {
    with_history(scans, move |scans| scans.history(scan_id)).await
}

/// What has changed from the older of two snapshots to the newer one.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn compare_snapshots(
    scan_id: u64,
    a: SnapshotId,
    b: SnapshotId,
    scans: State<'_, Scans>,
) -> Result<ComparisonReport, CommandError> {
    scans.compare(scan_id, a, b)
}

#[tauri::command]
async fn pin_snapshot(
    scan_id: u64,
    snapshot: SnapshotId,
    pinned: bool,
    scans: State<'_, Scans>,
) -> Result<History, CommandError> {
    with_history(scans, move |scans| {
        scans.pin_snapshot(scan_id, snapshot, pinned)
    })
    .await
}

#[tauri::command]
async fn remove_snapshot(
    scan_id: u64,
    snapshot: SnapshotId,
    scans: State<'_, Scans>,
) -> Result<History, CommandError> {
    with_history(scans, move |scans| scans.remove_snapshot(scan_id, snapshot)).await
}

/// The folders that were scanned before, the last one first.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn list_scanned_folders(scans: State<'_, Scans>) -> Vec<ScannedFolder> {
    scans.scanned_folders()
}

/// Saves finished scans from now on, or no longer.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn save_snapshots(enabled: bool, scans: State<'_, Scans>) -> Result<SettingsReport, CommandError> {
    Ok(scans
        .settings()
        .change(|file| file.save_snapshots(enabled))?)
}

#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn get_settings(scans: State<'_, Scans>) -> Result<SettingsReport, CommandError> {
    Ok(scans.settings().report()?)
}

/// Lets the user choose a folder that scans leave out from now on. Returns `None` if the dialog was
/// closed.
///
/// Runs off the main thread, which the dialog needs while this call waits for it.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn exclude_folder(
    window: WebviewWindow,
    scans: State<'_, Scans>,
) -> Result<Option<SettingsReport>, CommandError> {
    let picked = window
        .dialog()
        .file()
        .set_parent(&window)
        .set_title("Choose a folder to leave out of scans")
        .blocking_pick_folder();
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|error| {
        let message = format!("this folder cannot be left out: {error}");
        CommandError::new(ErrorCode::InvalidEntry, message)
    })?;
    let report = scans.settings().change(|file| file.exclude_path(&path))?;
    Ok(Some(report))
}

/// Leaves everything with a certain name out of scans.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn exclude_name(pattern: String, scans: State<'_, Scans>) -> Result<SettingsReport, CommandError> {
    Ok(scans
        .settings()
        .change(|file| file.exclude_name(&pattern))?)
}

/// Removes an entry from the list of what scans leave out. `entry` is its text, not a path.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn stop_excluding(entry: String, scans: State<'_, Scans>) -> Result<SettingsReport, CommandError> {
    Ok(scans
        .settings()
        .change(|file| file.stop_excluding(&entry))?)
}

/// Never suggests anything in a folder of the scan for removal.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn keep_folder(
    scan_id: u64,
    directory: NodeId,
    scans: State<'_, Scans>,
) -> Result<SettingsReport, CommandError> {
    scans.keep_folder(scan_id, directory)
}

/// Removes an entry from the list of folders to keep. `entry` is its text, not a path.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn stop_keeping(entry: String, scans: State<'_, Scans>) -> Result<SettingsReport, CommandError> {
    Ok(scans.settings().change(|file| file.stop_keeping(&entry))?)
}

/// Runs on a thread for blocking work: it looks at every file of what was picked.
async fn with_cleanups<T: Send + 'static>(
    cleanups: State<'_, Cleanups>,
    work: impl FnOnce(&Cleanups) -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    let cleanups = cleanups.inner().clone();
    tauri::async_runtime::spawn_blocking(move || work(&cleanups))
        .await
        .map_err(|error| {
            let message = format!("the cleanup did not finish: {error}");
            CommandError::new(ErrorCode::CleanupFailed, message)
        })?
}

/// What moving these to the trash would do. Nothing is changed. A newer preview takes its place, and
/// stops this one if it is still being made.
#[tauri::command]
async fn preview_cleanup(
    scan_id: u64,
    choices: Vec<Choice>,
    scans: State<'_, Scans>,
    cleanups: State<'_, Cleanups>,
) -> Result<CleanupPreview, CommandError> {
    let scans = scans.inner().clone();
    with_cleanups(cleanups, move |cleanups| {
        cleanups.preview(&scans, scan_id, &choices)
    })
    .await
}

/// What putting these back would do.
#[tauri::command]
async fn preview_restore(
    items: Vec<ItemId>,
    beside: bool,
    create_folders: bool,
    cleanups: State<'_, Cleanups>,
) -> Result<CleanupPreview, CommandError> {
    with_cleanups(cleanups, move |cleanups| {
        cleanups.preview_restore(&items, beside, create_folders)
    })
    .await
}

/// What removing these from the trash for good would do.
#[tauri::command]
async fn preview_purge(
    items: Vec<ItemId>,
    cleanups: State<'_, Cleanups>,
) -> Result<CleanupPreview, CommandError> {
    with_cleanups(cleanups, move |cleanups| cleanups.preview_purge(&items)).await
}

/// Carries out the last preview, once. `code` says which one the user has seen.
#[tauri::command(async)]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn run_cleanup(
    code: String,
    on_event: Channel<CleanupEvent>,
    scans: State<'_, Scans>,
    cleanups: State<'_, Cleanups>,
) -> Result<(), CommandError> {
    cleanups.run(&scans, &code, move |event| {
        // The run goes on without a window. What it did is in the journal.
        let _ = on_event.send(event);
    })
}

/// Stops the running cleanup before its next item. Also stops a preview that is being made, and the
/// one that waits can no longer be approved, so the UI calls this when its dialog is closed.
#[tauri::command]
#[expect(
    clippy::needless_pass_by_value,
    reason = "Tauri hands a command its arguments by value"
)]
fn cancel_cleanup(cleanups: State<'_, Cleanups>) {
    cleanups.cancel();
}

/// Everything that was moved to the trash, and where it is now.
#[tauri::command]
async fn get_cleanup_history(
    cleanups: State<'_, Cleanups>,
) -> Result<CleanupHistory, CommandError> {
    with_cleanups(cleanups, Cleanups::history).await
}
