import { invoke } from "@tauri-apps/api/core";
import type { NodeId, Tile } from "@/bindings";

/** Reads what a map of a folder shows. The first tile is the folder itself. */
export function getTreemap(scanId: number, directory: NodeId): Promise<Tile[]> {
  return invoke<Tile[]>("get_treemap", { scanId, directory });
}
