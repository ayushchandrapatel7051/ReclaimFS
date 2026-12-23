import { invoke } from "@tauri-apps/api/core";
import type { ComparisonReport, History, ScannedFolder, SnapshotId } from "@/bindings";

/** The earlier scans that a result can be compared with. Waits until the result itself is saved. */
export function getHistory(scanId: number): Promise<History> {
  return invoke<History>("get_history", { scanId });
}

/** What has changed from the older of two snapshots to the newer one. */
export function compareSnapshots(
  scanId: number,
  a: SnapshotId,
  b: SnapshotId,
): Promise<ComparisonReport> {
  return invoke<ComparisonReport>("compare_snapshots", { scanId, a, b });
}

/** Keeps a snapshot until somebody removes it, or lets it be thinned out again. */
export function pinSnapshot(
  scanId: number,
  snapshot: SnapshotId,
  pinned: boolean,
): Promise<History> {
  return invoke<History>("pin_snapshot", { scanId, snapshot, pinned });
}

/** Forgets a snapshot. */
export function removeSnapshot(scanId: number, snapshot: SnapshotId): Promise<History> {
  return invoke<History>("remove_snapshot", { scanId, snapshot });
}

/** The folders that were scanned before, the last one first. */
export function listScannedFolders(): Promise<ScannedFolder[]> {
  return invoke<ScannedFolder[]>("list_scanned_folders");
}
