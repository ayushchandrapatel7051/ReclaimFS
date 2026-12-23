//! Desktop application for `ReclaimFS`.
//!
//! A thin layer: every command calls into `reclaimfs-core` and returns what it says.

#[cfg(test)]
mod bindings;
mod error;
#[cfg(test)]
mod permissions;
mod scans;
mod settings;

use std::io;

use reclaimfs_core::duplicates::DuplicateReport;
use reclaimfs_core::explore::{DirectoryPage, LargeFiles, Sort, Tile};
use reclaimfs_core::snapshots::SnapshotId;
use reclaimfs_core::store::Store;
use reclaimfs_core::tree::NodeId;
use reclaimfs_core::volumes::{self, Volume};
use tauri::ipc::Channel;
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::error::{CommandError, ErrorCode};
use crate::scans::{
    AnalysisReport, ComparisonReport, DuplicateEvent, History, ScanEvent, ScanRoot, ScannedFolder,
    Scans,
};
use crate::settings::{SettingsReport, UserSettings};

fn main() -> tauri::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_target(false)
        .init();

    tauri::Builder::default()
        // Used from Rust only. No capability lets the web page call the plugin.
        .plugin(tauri_plugin_dialog::init())
        .manage(Scans::new(
            UserSettings::of_current_user(),
            // The only error is that there is no home directory.
            Store::path_of_current_user().ok(),
        ))
        .invoke_handler(tauri::generate_handler![
            list_volumes,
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
            save_snapshots
        ])
        .run(tauri::generate_context!())
}

/// Runs off the main thread, because a disk that stopped responding can block the call.
#[tauri::command(async)]
fn list_volumes() -> Result<Vec<Volume>, CommandError> {
    Ok(volumes::list()?)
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
) -> Result<u64, CommandError> {
    scans.start(root_id, move |event| on_event.send(event).is_ok())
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
