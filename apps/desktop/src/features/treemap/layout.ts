import { hierarchy, treemap } from "d3-hierarchy";
import type { Tile } from "@/bindings";

/** The strip at the top of a folder that holds its name, in CSS pixels. */
export const STRIP_HEIGHT = 18;

export interface Rect {
  x0: number;
  y0: number;
  x1: number;
  y1: number;
}

/** Where one tile is. Positions in the list of boxes are those of the tiles. */
export interface Box extends Rect {
  /** 0 for the open folder, 1 for what is directly in it. */
  depth: number;
  parent: number | null;
  children: number[];
  /** Whether the folder has room for its name above its contents. */
  strip: boolean;
}

export interface TreeMap {
  tiles: Tile[];
  boxes: Box[];
  /**
   * The items of the open folder without the gaps between them. A gap can swallow a sliver, which
   * would then have no position for the arrow keys to move by.
   */
  cells: Map<number, Rect>;
}

/** Gap between two neighbours in the open folder, and between two neighbours deeper down. */
const GAP = 2;
const DEEP_GAP = 1;

function childLists(tiles: Tile[]): number[][] {
  const children: number[][] = tiles.map(() => []);
  tiles.forEach((tile, index) => {
    if (tile.parent !== null) children[tile.parent]?.push(index);
  });
  return children;
}

/** Lays the tiles out as nested squarified rectangles. The list is already sorted. */
export function buildMap(tiles: Tile[], width: number, height: number): TreeMap {
  const children = childLists(tiles);
  const bytes = (index: number) => tiles[index]?.allocatedBytes ?? 0;
  /** What a folder uses besides its tiles stays empty, so that no tile grows to cover it. */
  const own = (index: number) => {
    const inside = children[index] ?? [];
    return Math.max(0, bytes(index) - inside.reduce((sum, child) => sum + bytes(child), 0));
  };

  const root = hierarchy(0, (index) => children[index]).sum(own);
  const hasStrip = (node: { depth: number; children?: unknown }, rect: Rect) =>
    node.depth > 0 &&
    node.children !== undefined &&
    rect.x1 - rect.x0 >= 40 &&
    rect.y1 - rect.y0 >= STRIP_HEIGHT + 16;
  const inset = (depth: number) => (depth === 0 ? 0 : depth === 1 ? GAP : DEEP_GAP);
  const laidOut = treemap<number>()
    .size([width, height])
    .paddingInner((node) => (node.depth === 0 ? GAP : DEEP_GAP))
    .paddingLeft((node) => inset(node.depth))
    .paddingRight((node) => inset(node.depth))
    .paddingBottom((node) => inset(node.depth))
    .paddingTop((node) => (hasStrip(node, node) ? STRIP_HEIGHT : inset(node.depth)))(root);

  const boxes: Box[] = tiles.map((tile, index) => ({
    x0: 0,
    y0: 0,
    x1: 0,
    y1: 0,
    depth: 0,
    parent: tile.parent,
    children: children[index] ?? [],
    strip: false,
  }));
  laidOut.each((node) => {
    const box = boxes[node.data];
    if (!box) return;
    const { x0, y0, x1, y1, depth } = node;
    Object.assign(box, { x0, y0, x1, y1, depth, strip: hasStrip(node, node) });
  });

  return { tiles, boxes, cells: cellsOf(children[0] ?? [], bytes, width, height) };
}

function cellsOf(
  items: number[],
  bytes: (index: number) => number,
  width: number,
  height: number,
): Map<number, Rect> {
  const total = bytes(0);
  const root = hierarchy(0, (index) => (index === 0 ? items : undefined)).sum((index) =>
    index === 0
      ? Math.max(0, total - items.reduce((sum, item) => sum + bytes(item), 0))
      : bytes(index),
  );
  // Half a gap more on every side, which is the area that the gapped layout divides.
  const laidOut = treemap<number>().size([width + GAP, height + GAP])(root);
  return new Map(
    (laidOut.children ?? []).map(({ data, x0, y0, x1, y1 }) => [data, { x0, y0, x1, y1 }]),
  );
}

function contains({ x0, y0, x1, y1 }: Rect, x: number, y: number): boolean {
  return x >= x0 && x < x1 && y >= y0 && y < y1;
}

/**
 * The deepest tile at a point. A gap belongs to the folder around it. `null` where only the open
 * folder itself is.
 */
export function hitTest({ boxes }: TreeMap, x: number, y: number): number | null {
  let found = 0;
  for (;;) {
    const inside = boxes[found]?.children.find((child) => {
      const box = boxes[child];
      return box !== undefined && contains(box, x, y);
    });
    if (inside === undefined) return found === 0 ? null : found;
    found = inside;
  }
}

/** The item of the open folder that is this tile or holds it. */
export function topItem({ boxes }: TreeMap, index: number): number {
  let at = index;
  for (let parent = boxes[at]?.parent; parent; parent = boxes[at]?.parent) at = parent;
  return at;
}
