import { Channel, invoke } from "@tauri-apps/api/core";
import type { Choice, CleanupEvent, CleanupHistory, CleanupPreview, ItemId } from "@/bindings";

/**
 * What moving these to the trash would do. Nothing is changed. Every preview takes the place of the one
 * before it, so only the last one can be carried out.
 */
export function previewCleanup(scanId: number, choices: Choice[]): Promise<CleanupPreview> {
  return invoke<CleanupPreview>("preview_cleanup", { scanId, choices });
}

/**
 * What putting these back would do. With `beside`, an item whose old name is taken gets a free name next
 * to it. With `createFolders`, folders around it that are gone are created again.
 */
export function previewRestore(
  items: ItemId[],
  { beside = false, createFolders = false } = {},
): Promise<CleanupPreview> {
  return invoke<CleanupPreview>("preview_restore", { items, beside, createFolders });
}

/** What removing these from the trash for good would do. */
export function previewPurge(items: ItemId[]): Promise<CleanupPreview> {
  return invoke<CleanupPreview>("preview_purge", { items });
}

/** Carries out the preview with this code, once. Events can arrive before this resolves. */
export function runCleanup(code: string, onEvent: (event: CleanupEvent) => void): Promise<void> {
  const channel = new Channel<CleanupEvent>();
  channel.onmessage = onEvent;
  return invoke("run_cleanup", { code, onEvent: channel });
}

/** Stops the running cleanup before its next item. */
export function cancelCleanup(): Promise<void> {
  return invoke("cancel_cleanup");
}

/** Everything that was moved to the trash, the last first, and where it is now. */
export function getCleanupHistory(): Promise<CleanupHistory> {
  return invoke<CleanupHistory>("get_cleanup_history");
}
