import { invoke } from "@tauri-apps/api/core";
import type { NodeId, SettingsReport } from "@/bindings";

export function getSettings(): Promise<SettingsReport> {
  return invoke<SettingsReport>("get_settings");
}

/** Saves finished scans from now on, or no longer. */
export function saveSnapshots(enabled: boolean): Promise<SettingsReport> {
  return invoke<SettingsReport>("save_snapshots", { enabled });
}

/** Lets the user choose a folder that scans leave out from now on. `null` if the dialog was closed. */
export function excludeFolder(): Promise<SettingsReport | null> {
  return invoke<SettingsReport | null>("exclude_folder");
}

/** Leaves everything with a certain name out of scans. `*` and `?` stand for other characters. */
export function excludeName(pattern: string): Promise<SettingsReport> {
  return invoke<SettingsReport>("exclude_name", { pattern });
}

/** Removes an entry of `exclude`, given as it is in the report. */
export function stopExcluding(entry: string): Promise<SettingsReport> {
  return invoke<SettingsReport>("stop_excluding", { entry });
}

/** Never suggests anything in a folder of the scan for removal. The analysis is another one then. */
export function keepFolder(scanId: number, directory: NodeId): Promise<SettingsReport> {
  return invoke<SettingsReport>("keep_folder", { scanId, directory });
}

/** Removes an entry of `keep`, given as it is in the report. The analysis is another one then. */
export function stopKeeping(entry: string): Promise<SettingsReport> {
  return invoke<SettingsReport>("stop_keeping", { entry });
}
