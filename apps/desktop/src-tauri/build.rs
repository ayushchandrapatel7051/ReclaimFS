//! Generates the Tauri context and one permission per command.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Commands named here are callable only through a capability. Without this list, Tauri lets the
    // web page call every command.
    let manifest = tauri_build::AppManifest::new().commands(&[
        "list_volumes",
        "browse_volume",
        "browse_page",
        "close_listing",
        "pick_root",
        "start_scan",
        "cancel_scan",
        "get_children",
        "find_child",
        "get_treemap",
        "list_large_files",
        "get_analysis",
        "find_duplicates",
        "cancel_duplicates",
        "list_duplicate_groups",
        "get_history",
        "compare_snapshots",
        "pin_snapshot",
        "remove_snapshot",
        "list_scanned_folders",
        "get_settings",
        "exclude_folder",
        "exclude_name",
        "stop_excluding",
        "keep_folder",
        "stop_keeping",
        "save_snapshots",
        "preview_cleanup",
        "preview_restore",
        "preview_purge",
        "run_cleanup",
        "cancel_cleanup",
        "get_cleanup_history",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))?;
    Ok(())
}
