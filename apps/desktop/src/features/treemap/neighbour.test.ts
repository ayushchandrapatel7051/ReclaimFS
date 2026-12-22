import { describe, expect, it } from "vitest";
import type { Tile } from "@/bindings";
import { buildMap, type Rect } from "./layout";
import { neighbour, type Direction } from "./neighbour";

const rect = (x0: number, y0: number, x1: number, y1: number): Rect => ({ x0, y0, x1, y1 });

/** A tall tile on the left, three stacked to its right and one below those three. */
const rects = new Map([
  [1, rect(0, 0, 50, 100)],
  [2, rect(50, 0, 100, 20)],
  [3, rect(50, 20, 100, 60)],
  [4, rect(50, 60, 100, 80)],
  [5, rect(50, 80, 100, 100)],
]);

describe("neighbour", () => {
  it.each<[number, Direction, number | null]>([
    [1, "right", 3],
    [3, "left", 1],
    [3, "up", 2],
    [3, "down", 4],
    [4, "down", 5],
    [1, "left", null],
    [2, "up", null],
    [5, "down", null],
    [1, "up", null],
  ])("goes from %d %s to %s", (from, direction, to) => {
    expect(neighbour(rects, from, direction)).toBe(to);
  });

  it("stays put on a tile that it does not know", () => {
    expect(neighbour(rects, 9, "up")).toBeNull();
  });
});

/** The same numbers in every run. */
function sequence(seed: number): () => number {
  let state = seed;
  return () => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state / 2 ** 32;
  };
}

function reachable(cells: Map<number, Rect>, start: number): Set<number> {
  const found = new Set([start]);
  for (const from of found) {
    for (const direction of ["left", "right", "up", "down"] as const) {
      const next = neighbour(cells, from, direction);
      if (next !== null) found.add(next);
    }
  }
  return found;
}

it("reaches every item of the open folder from the largest, on many maps", () => {
  const random = sequence(3);
  for (let round = 0; round < 300; round += 1) {
    const count = 2 + Math.floor(random() * 60);
    const sizes = Array.from({ length: count }, () => 1 + Math.floor(random() ** 6 * 1e6)).sort(
      (a, b) => b - a,
    );
    const total = sizes.reduce((sum, size) => sum + size, 0);
    const tiles: Tile[] = [
      { type: "smaller", parent: null, allocatedBytes: total, count: 0 },
      ...sizes.map((allocatedBytes): Tile => ({
        type: "smaller",
        parent: 0,
        allocatedBytes,
        count: 1,
      })),
    ];
    const width = 120 + Math.floor(random() * 1300);
    const height = 80 + Math.floor(random() * 800);
    const { cells } = buildMap(tiles, width, height);
    expect(reachable(cells, 1).size, `${String(width)}x${String(height)} #${String(round)}`).toBe(
      count,
    );
  }
});
