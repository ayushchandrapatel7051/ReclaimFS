import { invoke } from "@tauri-apps/api/core";
import type { NodeId, SnapshotId, Tile } from "@/bindings";

/**
 * Reads what a map of a folder shows. The first tile is the folder itself. With `since`, each says how
 * it has changed since that snapshot.
 */
export function getTreemap(
  scanId: number,
  directory: NodeId,
  since: SnapshotId | null,
): Promise<Tile[]> {
  return invoke<Tile[]>("get_treemap", { scanId, directory, since });
}
