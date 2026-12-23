import { Channel, invoke } from "@tauri-apps/api/core";
import type { DuplicateEvent, DuplicateReport } from "@/bindings";

/** Starts to look for files with the same content. It reads files. Events can arrive before this resolves. */
export function findDuplicates(
  scanId: number,
  minBytes: number,
  onEvent: (event: DuplicateEvent) => void,
): Promise<void> {
  const channel = new Channel<DuplicateEvent>();
  channel.onmessage = onEvent;
  return invoke("find_duplicates", { scanId, minBytes, onEvent: channel });
}

export function cancelDuplicates(scanId: number): Promise<void> {
  return invoke("cancel_duplicates", { scanId });
}

/** Resolves with `null` if no search of this scan has finished yet. */
export function listDuplicateGroups(
  scanId: number,
  offset: number,
  limit: number,
): Promise<DuplicateReport | null> {
  return invoke<DuplicateReport | null>("list_duplicate_groups", { scanId, offset, limit });
}
