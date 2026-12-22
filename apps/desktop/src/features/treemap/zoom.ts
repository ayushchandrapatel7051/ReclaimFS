import type { Rect, TreeMap } from "./layout";

function tileOf(map: TreeMap, id: number): Rect | undefined {
  return map.boxes[
    map.tiles.findIndex((tile, index) => index > 0 && tile.type === "item" && tile.id === id)
  ];
}

/**
 * Shows where a new map comes from: a folder that was opened grows out of its tile, and the folder
 * above shrinks around the tile of the one that was left. Input already works on the new map.
 */
export function zoom(element: HTMLElement, before: TreeMap, after: TreeMap): void {
  const [left, entered] = [before.tiles[0], after.tiles[0]];
  if (left?.type !== "item" || entered?.type !== "item") return;
  if (typeof element.animate !== "function") return;
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  const width = element.clientWidth;
  const height = element.clientHeight;

  const inner = tileOf(before, entered.id);
  const outer = tileOf(after, left.id);
  let from: string;
  if (inner) {
    const [x, y] = [(inner.x1 - inner.x0) / width, (inner.y1 - inner.y0) / height];
    from = `translate(${String(inner.x0)}px, ${String(inner.y0)}px) scale(${String(x)}, ${String(y)})`;
  } else if (outer && outer.x1 > outer.x0 && outer.y1 > outer.y0) {
    const [x, y] = [width / (outer.x1 - outer.x0), height / (outer.y1 - outer.y0)];
    from = `scale(${String(x)}, ${String(y)}) translate(${String(-outer.x0)}px, ${String(-outer.y0)}px)`;
  } else {
    return;
  }
  element.animate([{ transform: from }, { transform: "none" }], {
    duration: 200,
    easing: "ease-out",
  });
}
