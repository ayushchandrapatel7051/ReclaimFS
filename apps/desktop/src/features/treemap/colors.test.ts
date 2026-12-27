/// <reference types="node" />
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// Vitest hands out an empty string for an imported stylesheet.
const css = readFileSync("src/index.css", "utf8");

/** The light and the dark value of a token. */
function colors(token: string): [string, string] {
  const found = new RegExp(`--${token}: light-dark\\((#\\w{6}), (#\\w{6})\\);`).exec(css);
  if (!found?.[1] || !found[2]) throw new Error(`index.css has no --${token}`);
  return [found[1], found[2]];
}

/** Relative luminance as WCAG 2 defines it. */
function luminance(hex: string): number {
  const [red, green, blue] = [1, 3, 5].map((at) => {
    const value = parseInt(hex.slice(at, at + 2), 16) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * (red ?? 0) + 0.7152 * (green ?? 0) + 0.0722 * (blue ?? 0);
}

function contrast(a: string, b: string): number {
  const [low, high] = [luminance(a), luminance(b)].sort((x, y) => x - y);
  return ((high ?? 0) + 0.05) / ((low ?? 0) + 0.05);
}

describe.each([
  ["light", 0],
  ["dark", 1],
] as const)("the map in the %s appearance", (_, appearance) => {
  it.each([
    ["tile-folder-1", "foreground"],
    ["tile-folder-2", "foreground"],
    ["tile-folder-3", "foreground"],
    ["tile-folder-4", "foreground"],
    ["tile-folder-5", "foreground"],
    ["tile-folder-6", "foreground"],
    ["tile-file", "foreground"],
    ["tile-smaller", "muted-foreground"],
  ])("keeps labels on %s readable", (tile, text) => {
    expect(contrast(colors(tile)[appearance], colors(text)[appearance])).toBeGreaterThanOrEqual(
      4.5,
    );
  });

  it("gives the six branches distinct hues", () => {
    const hues = [1, 2, 3, 4, 5, 6].map(
      (index) => colors(`tile-folder-${String(index)}`)[appearance],
    );
    expect(new Set(hues).size).toBe(6);
  });
});

describe.each([
  ["light", 0],
  ["dark", 1],
] as const)("the map while comparing, in the %s appearance", (_, appearance) => {
  it.each([
    ["change-shrunk-much", "foreground"],
    ["change-shrunk", "foreground"],
    ["change-same", "foreground"],
    ["change-grown", "foreground"],
    ["change-grown-much", "foreground"],
    ["change-new", "foreground"],
    ["change-new-stripe", "foreground"],
    ["change-unknown", "foreground"],
    ["change-unknown", "muted-foreground"],
  ])("keeps labels on %s readable in %s", (tile, text) => {
    expect(contrast(colors(tile)[appearance], colors(text)[appearance])).toBeGreaterThanOrEqual(
      4.5,
    );
  });

  it.each(["shrunk", "grown"])("sets a big change further from the middle when %s", (side) => {
    const same = colors("change-same")[appearance];
    expect(contrast(colors(`change-${side}-much`)[appearance], same)).toBeGreaterThan(
      contrast(colors(`change-${side}`)[appearance], same),
    );
  });
});
