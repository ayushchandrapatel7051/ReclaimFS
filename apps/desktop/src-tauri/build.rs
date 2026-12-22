//! Generates the Tauri context and one permission per command.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Commands named here are callable only through a capability. Without this list, Tauri lets the
    // web page call every command.
    let manifest = tauri_build::AppManifest::new().commands(&[
        "list_volumes",
        "pick_root",
        "start_scan",
        "cancel_scan",
    ]);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))?;
    Ok(())
}
