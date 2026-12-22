import type { Kind, Tile } from "@/bindings";
import { formatQuantity, formatShare, formatSize } from "@/lib/format";
import { titleOf } from "./labels";

const KINDS: Record<Kind, string> = {
  directory: "folder",
  file: "file",
  symlink: "link",
  other: "special file",
};

export interface Description {
  title: string;
  size: string;
  share: string;
  /** The folders between the open one and the tile, empty for an item of the open folder. */
  path: string;
  /** The kind, and for a folder how many files are in it. */
  detail: string;
  /** For a screen reader. */
  spoken: string;
}

export function describeTile(tiles: Tile[], index: number): Description | null {
  const tile = tiles[index];
  const root = tiles[0];
  if (!tile || !root) return null;

  const names: string[] = [];
  for (let at = tile.parent; at;) {
    const folder = tiles[at];
    if (folder?.type !== "item") break;
    names.unshift(folder.name);
    at = folder.parent;
  }

  const item = tile.type === "item" ? tile : null;
  const title = titleOf(tile);
  const size = formatSize(tile.allocatedBytes, item?.complete ?? true);
  const share = formatShare(tile.allocatedBytes, root.allocatedBytes);
  const kind = item ? KINDS[item.kind] : null;
  let detail = kind ? kind.charAt(0).toUpperCase() + kind.slice(1) : "Too small to show one by one";
  if (item?.kind === "directory") detail += `, ${formatQuantity(item.fileCount, "file")}`;

  return {
    title,
    size,
    share,
    path: names.join("/"),
    detail,
    spoken: [title, ...(kind ? [kind] : []), size, share].join(", "),
  };
}
