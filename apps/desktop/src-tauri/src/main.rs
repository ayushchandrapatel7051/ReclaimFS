//! Desktop application for `ReclaimFS`.
//!
//! A thin layer: every command calls into `reclaimfs-core` and returns what it says.

#[cfg(test)]
mod bindings;
mod error;
#[cfg(test)]
mod permissions;
mod scans;

use std::io;

use reclaimfs_core::explore::{DirectoryPage, LargeFiles, Sort, Tile};
use reclaimfs_core::tree::NodeId;
use reclaimfs_core::volumes::{self, Volume};
use tauri::ipc::Channel;
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::error::{CommandError, ErrorCode};
use crate::scans::{ScanEvent, ScanRoot, Scans};

fn main() -> tauri::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_target(false)
        .init();

    tauri::Builder::default()
        // Used from Rust only. No capability lets the web page call the plugin.
        .plugin(tauri_plugin_dialog::init())
        .manage(Scans::default())
        .invoke_handler(tauri::generate_handler![
            list_volumes,
            pick_root,
            start_scan,
            cancel_scan,
            get_children,
            find_child,
            get_treemap,
            list_large_files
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
    offset: usize,
    limit: usize,
    scans: State<'_, Scans>,
) -> Result<DirectoryPage, CommandError> {
    scans
        .results()
        .children(scan_id, directory, sort, offset, limit)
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
    child: NodeId,
    scans: State<'_, Scans>,
) -> Result<Option<usize>, CommandError> {
    scans.results().position(scan_id, directory, sort, child)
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
    scans: State<'_, Scans>,
) -> Result<Vec<Tile>, CommandError> {
    scans.results().treemap(scan_id, directory)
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
