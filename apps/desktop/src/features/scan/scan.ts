import { Channel, invoke } from "@tauri-apps/api/core";
import type { CommandError } from "@/lib/command-error";

/** A folder the user picked. Scans refer to it by `id`, so no path goes back to Rust. */
export interface ScanRoot {
  id: number;
  /** For display only. */
  path: string;
}

export type Kind = "directory" | "file" | "symlink" | "other";

/** Why the scan did not count an item. */
export type Boundary = "mountPoint" | "otherFileSystem" | "excluded";

/** Mirrors `reclaimfs_core::scan::LargestEntry`. */
export interface LargestEntry {
  name: string;
  kind: Kind;
  allocatedBytes: number;
  apparentBytes: number;
  fileCount: number;
  /** Whether everything below could be read. If not, the sizes are lower limits. */
  complete: boolean;
  boundary: Boundary | null;
}

export interface UnreadableDirectory {
  path: string;
  reason: string;
}

/** Mirrors `reclaimfs_core::scan::ScanReport`. */
export interface ScanReport {
  root: string;
  allocatedBytes: number;
  apparentBytes: number;
  fileCount: number;
  /** Includes the scanned folder. */
  directoryCount: number;
  /** Whether everything could be read. If not, the sizes are lower limits. */
  complete: boolean;
  unreadableCount: number;
  /** At most 100 of them. `unreadableCount` is the full number. */
  unreadable: UnreadableDirectory[];
  vanishedCount: number;
  /** At most 10, largest first. */
  largest: LargestEntry[];
  elapsedMs: number;
}

export interface Progress {
  entries: number;
  allocatedBytes: number;
  currentDirectory: string;
  /** From 0 to 1, or `null` when it cannot be known. */
  fraction: number | null;
}

/** A scan sends any number of `progress` events and then exactly one of the others. */
export type ScanEvent =
  | ({ type: "progress" } & Progress)
  | { type: "finished"; report: ScanReport }
  | { type: "cancelled" }
  | { type: "failed"; error: CommandError };

/** Opens the folder dialog. Resolves with `null` when it was closed. */
export function pickRoot(): Promise<ScanRoot | null> {
  return invoke<ScanRoot | null>("pick_root");
}

/** Resolves with the scan id. Events can arrive before it does. */
export function startScan(rootId: number, onEvent: (event: ScanEvent) => void): Promise<number> {
  const channel = new Channel<ScanEvent>();
  channel.onmessage = onEvent;
  return invoke<number>("start_scan", { rootId, onEvent: channel });
}

export function cancelScan(scanId: number): Promise<void> {
  return invoke("cancel_scan", { scanId });
}
