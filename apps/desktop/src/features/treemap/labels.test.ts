import { describe, expect, it } from "vitest";
import type { Tile } from "@/bindings";
import { fitText, labelsFor } from "./labels";
import type { Box } from "./layout";

/** Every letter is 10 pixels wide. */
const measure = (text: string) => Array.from(text).length * 10;

describe("fitText", () => {
  it("leaves a text that fits", () => {
    expect(fitText("models", 60, measure)).toBe("models");
  });

  it.each([
    ["node_modules", 70, "node_m…"],
    ["package-001", 80, "pack…001"],
    ["step-8000.pt", 110, "ste…8000.pt"],
    ["embedder.safetensors", 70, "embedd…"],
  ])("shortens %s to %d pixels as %s", (text, width, expected) => {
    expect(fitText(text, width, measure)).toBe(expected);
  });

  it("gives up when too little would be left", () => {
    expect(fitText("models", 30, measure)).toBeNull();
    expect(fitText("models", 0, measure)).toBeNull();
  });

  it("does not cut a letter in two", () => {
    const family = "👩‍👩‍👧";
    const letters = (text: string) => Array.from(new Intl.Segmenter().segment(text)).length * 10;
    expect(fitText(family.repeat(8), 40, letters)).toBe(`${family.repeat(3)}…`);
  });
});

const box = (width: number, height: number, over: Partial<Box> = {}): Box => ({
  x0: 0,
  y0: 0,
  x1: width,
  y1: height,
  depth: 1,
  parent: 0,
  children: [],
  strip: false,
  ...over,
});

const file = {
  type: "item",
  parent: 0,
  allocatedBytes: 2048,
  id: 1,
  name: "notes.md",
  kind: "file",
  fileCount: 0,
  complete: true,
  change: null,
} satisfies Tile;

const texts = (at: Box, tile: Tile) => labelsFor(at, tile, measure).map(({ text }) => text);

describe("labelsFor", () => {
  it("puts the size under the name, or next to it in a flat tile", () => {
    const tall = labelsFor(box(100, 60), file, measure);
    expect(tall.map(({ text }) => text)).toEqual(["notes.md", "2.0 KiB"]);
    expect(tall[1]?.x).toBe(tall[0]?.x);
    const flat = labelsFor(box(200, 20), file, measure);
    expect(flat[1]?.y).toBe(flat[0]?.y);
  });

  it("leaves out what does not fit", () => {
    expect(texts(box(90, 20), file)).toEqual(["notes.md"]);
    expect(texts(box(100, 14), file)).toEqual([]);
    expect(texts(box(30, 60), file)).toEqual([]);
  });

  it("names nothing on the open folder, or on a folder whose contents leave no strip", () => {
    expect(texts(box(200, 200, { depth: 0 }), file)).toEqual([]);
    expect(texts(box(200, 30, { children: [2] }), file)).toEqual([]);
  });

  it("marks a lower limit and words smaller items shortly where space is tight", () => {
    expect(texts(box(100, 60), { ...file, complete: false })).toEqual(["notes.md", "≥ 2.0 KiB"]);
    const rest: Tile = { type: "smaller", parent: 0, allocatedBytes: 2048, count: 85 };
    expect(texts(box(200, 60), rest)[0]).toBe("85 smaller items");
    expect(texts(box(120, 60), rest)[0]).toBe("85 smaller");
    expect(texts(box(60, 60), rest)).toEqual([]);
  });
});

describe("labelsFor while comparing", () => {
  const grown = { ...file, change: { type: "known", bytes: 1024, exact: true } } satisfies Tile;
  const compared = (at: Box, tile: Tile) =>
    labelsFor(at, tile, measure, true).map(({ text }) => text);

  it("adds the change under the size, or on one line with it", () => {
    expect(compared(box(100, 60), grown)).toEqual(["notes.md", "2.0 KiB", "+1.0 KiB"]);
    expect(compared(box(200, 40), grown)).toEqual(["notes.md", "2.0 KiB · +1.0 KiB"]);
  });

  it("drops the size before the change where only one of them fits", () => {
    expect(compared(box(100, 40), grown)).toEqual(["notes.md", "+1.0 KiB"]);
    expect(compared(box(180, 20), grown)).toEqual(["notes.md", "+1.0 KiB"]);
  });

  it.each([
    [{ type: "new" }, "new"],
    [{ type: "known", bytes: 0, exact: true }, "no change"],
    [{ type: "known", bytes: -1024, exact: false }, "≈ −1.0 KiB"],
  ] as const)("words %o as %s", (change, expected) => {
    expect(compared(box(160, 60), { ...file, change })).toContain(expected);
  });

  it("says nothing about a tile too small to be recorded", () => {
    expect(compared(box(100, 60), { ...file, change: { type: "small" } })).toEqual([
      "notes.md",
      "2.0 KiB",
    ]);
  });
});
