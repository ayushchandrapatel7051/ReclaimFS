import { describe, expect, it } from "vitest";
import type { Tile } from "@/bindings";
import { getTreemap } from "./tiles";
import { buildMap, hitTest, STRIP_HEIGHT, topItem, type Box } from "./layout";
import { installBackend } from "@/test/backend";
import { Channel, invoke } from "@tauri-apps/api/core";

const item = (parent: number | null, allocatedBytes: number, id: number): Tile => ({
  type: "item",
  parent,
  allocatedBytes,
  id,
  name: `item-${String(id)}`,
  kind: "directory",
  fileCount: 0,
  complete: true,
  change: null,
});

const area = ({ x0, y0, x1, y1 }: Box) => (x1 - x0) * (y1 - y0);

/** A folder with a large and a small folder, the large one with two files. */
const tiles = [item(null, 100, 0), item(0, 75, 1), item(0, 25, 2), item(1, 50, 3), item(1, 25, 4)];

async function inventedTiles(): Promise<Tile[]> {
  installBackend();
  const onEvent = new Channel();
  const scanId = await new Promise<number>((resolve) => {
    onEvent.onmessage = (event) => {
      const { type, scanId } = event as { type: string; scanId: number };
      if (type === "finished") resolve(scanId);
    };
    void invoke("start_scan", { rootId: 0, onEvent });
  });
  return getTreemap(scanId, 0, null);
}

describe("buildMap", () => {
  it("gives every tile of a folder an area in proportion to its bytes", () => {
    const { boxes } = buildMap([item(null, 100, 0), item(0, 60, 1), item(0, 40, 2)], 1002, 1002);
    const [, large, small] = boxes;
    if (!large || !small) throw new Error("boxes are missing");
    expect(area(large) / area(small)).toBeCloseTo(1.5, 1);
  });

  it("leaves room for the space of a folder itself instead of growing its tiles", () => {
    const { boxes } = buildMap([item(null, 100, 0), item(0, 50, 1)], 200, 100);
    const [, half] = boxes;
    if (!half) throw new Error("box is missing");
    expect(area(half) / (200 * 100)).toBeCloseTo(0.5, 1);
  });

  it("parts neighbours by 2 px in the open folder and by 1 px deeper down", () => {
    const { boxes } = buildMap(tiles, 402, 200);
    const [, large, small, first, second] = boxes;
    if (!large || !small || !first || !second) throw new Error("boxes are missing");
    expect(small.x0 - large.x1).toBeCloseTo(2);
    expect(second.x0 >= first.x1 ? second.x0 - first.x1 : second.y0 - first.y1).toBeCloseTo(1);
  });

  it("keeps a strip above the contents of a folder, and none for the open folder", () => {
    const { boxes } = buildMap(tiles, 400, 200);
    const [root, large, , first] = boxes;
    if (!root || !large || !first) throw new Error("boxes are missing");
    expect(root.strip).toBe(false);
    expect(large.y0).toBe(0);
    expect(large.strip).toBe(true);
    expect(first.y0 - large.y0).toBeCloseTo(STRIP_HEIGHT);
  });

  it("keeps no strip in a folder that is too small for one", () => {
    const { boxes } = buildMap(tiles, 400, 30);
    expect(boxes.some(({ strip }) => strip)).toBe(false);
  });

  it.each([
    [0, 0],
    [3, 2],
    [120, 80],
  ])("copes with a map of %d by %d pixels", (width, height) => {
    for (const box of buildMap(tiles, width, height).boxes) {
      expect([box.x0, box.y0, box.x1, box.y1].every(Number.isFinite)).toBe(true);
      expect(box.x1).toBeGreaterThanOrEqual(box.x0);
      expect(box.y1).toBeGreaterThanOrEqual(box.y0);
    }
  });
});

describe("hitTest", () => {
  const map = buildMap(tiles, 400, 200);
  const centre = (index: number) => {
    const box = map.boxes[index];
    if (!box) throw new Error("box is missing");
    return [(box.x0 + box.x1) / 2, (box.y0 + box.y1) / 2] as const;
  };

  it("finds the deepest tile", () => {
    expect(hitTest(map, ...centre(3))).toBe(3);
    expect(hitTest(map, ...centre(2))).toBe(2);
  });

  it("gives a gap and a strip to the folder around it", () => {
    const large = map.boxes[1];
    if (!large) throw new Error("box is missing");
    expect(hitTest(map, large.x0 + 1, large.y0 + 1)).toBe(1);
    expect(hitTest(map, large.x0 + 1, large.y1 - 1)).toBe(1);
  });

  it("finds nothing between the items of the open folder or outside", () => {
    const large = map.boxes[1];
    if (!large) throw new Error("box is missing");
    expect(hitTest(map, large.x1 + 1, 100)).toBeNull();
    expect(hitTest(map, -1, 10)).toBeNull();
    expect(hitTest(map, 401, 10)).toBeNull();
  });

  it("finds every large enough tile of a real listing at its own corner", async () => {
    const listing = await inventedTiles();
    const real = buildMap(listing, 900, 600);
    expect(listing.length).toBeGreaterThan(1000);
    real.boxes.forEach((box, index) => {
      if (index === 0 || box.x1 - box.x0 < 4 || box.y1 - box.y0 < 4) return;
      // A folder keeps at least one pixel of itself at its left edge.
      expect(hitTest(real, box.x0 + 0.5, (box.y0 + box.y1) / 2)).toBe(index);
    });
  });
});

it("names the item of the open folder that holds a tile", () => {
  const map = buildMap(tiles, 400, 200);
  expect([1, 2, 3, 4].map((index) => topItem(map, index))).toEqual([1, 2, 1, 1]);
});
