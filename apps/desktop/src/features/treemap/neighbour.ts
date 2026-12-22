import type { Rect } from "./layout";

export type Direction = "left" | "right" | "up" | "down";

/** Only for rounding errors of the layout. A sliver can be far narrower than a pixel. */
const TOLERANCE = 1e-6;

/** The rectangle seen so that the wanted direction is always towards larger `near` values. */
function facing({ x0, y0, x1, y1 }: Rect, direction: Direction) {
  switch (direction) {
    case "right":
      return { near: x0, far: x1, from: y0, to: y1 };
    case "left":
      return { near: -x1, far: -x0, from: y0, to: y1 };
    case "down":
      return { near: y0, far: y1, from: x0, to: x1 };
    case "up":
      return { near: -y1, far: -y0, from: x0, to: x1 };
  }
}

/**
 * The neighbour of a rectangle in one direction: of those beyond its edge and level with it, the
 * closest one, and of equally close ones the one nearest to its middle line. `null` at the edge.
 */
export function neighbour(
  rects: Map<number, Rect>,
  current: number,
  direction: Direction,
): number | null {
  const start = rects.get(current);
  if (!start) return null;
  const origin = facing(start, direction);
  const middle = (origin.from + origin.to) / 2;

  let best: { index: number; gap: number; aside: number } | null = null;
  for (const [index, rect] of rects) {
    const other = facing(rect, direction);
    const gap = other.near - origin.far;
    const overlap = Math.min(origin.to, other.to) - Math.max(origin.from, other.from);
    if (index === current || gap < -TOLERANCE || overlap <= 0) continue;
    const aside = Math.max(0, other.from - middle, middle - other.to);
    if (
      !best ||
      gap < best.gap - TOLERANCE ||
      (gap <= best.gap + TOLERANCE && aside < best.aside)
    ) {
      best = { index, gap, aside };
    }
  }
  return best?.index ?? null;
}
