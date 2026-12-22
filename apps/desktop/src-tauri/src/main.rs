//! Desktop application for `ReclaimFS`.
//!
//! A thin layer: every command calls into `reclaimfs-core` and returns what it says.

use std::error::Error;
use std::io;

use reclaimfs_core::volumes::{self, Volume};

fn main() -> tauri::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_target(false)
        .init();

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![list_volumes])
        .run(tauri::generate_context!())
}

/// Runs off the main thread, because a disk that stopped responding can block the call.
#[tauri::command(async)]
fn list_volumes() -> Result<Vec<Volume>, String> {
    volumes::list().map_err(|error| describe(&error))
}

/// Joins an error and everything that caused it, for display.
fn describe(error: &dyn Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}
