import type { NodeId, Tile } from "@/bindings";

export const FOLDER_COLORS = 6;

/** Directories arrive largest first. Assign the palette in that order, independently
 * of the user's current list sort, so the largest neighbours always differ. */
export function folderPalette(tiles: Tile[]) {
  const palette = new Map<NodeId, number>();
  for (const tile of tiles) {
    if (tile.parent === 0 && tile.type === "item" && tile.kind === "directory") {
      palette.set(tile.id, palette.size % FOLDER_COLORS);
    }
  }
  return palette;
}
