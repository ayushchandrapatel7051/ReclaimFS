import { afterEach, describe, expect, it, vi } from "vitest";
import type { Tile } from "@/bindings";
import { buildMap } from "./layout";
import { zoom } from "./zoom";

const item = (parent: number | null, allocatedBytes: number, id: number): Tile => ({
  type: "item",
  parent,
  allocatedBytes,
  id,
  name: String(id),
  kind: "directory",
  fileCount: 0,
  complete: true,
  change: null,
});

const outer = buildMap([item(null, 100, 0), item(0, 50, 1), item(0, 50, 2)], 202, 100);
const inner = buildMap([item(null, 50, 2), item(0, 50, 3)], 202, 100);

function play(before: typeof outer, after: typeof outer, reducedMotion = false) {
  vi.stubGlobal("matchMedia", () => ({ matches: reducedMotion }));
  const element = document.createElement("div");
  Object.defineProperties(element, {
    clientWidth: { value: 202 },
    clientHeight: { value: 100 },
  });
  const animate = vi.fn();
  element.animate = animate;
  zoom(element, before, after);
  return animate;
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("zoom", () => {
  it("grows an opened folder out of its tile", () => {
    expect(play(outer, inner)).toHaveBeenCalledWith(
      [{ transform: "translate(102px, 0px) scale(0.49504950495049505, 1)" }, { transform: "none" }],
      { duration: 200, easing: "ease-out" },
    );
  });

  it("shrinks the folder above around the tile of the one that was left", () => {
    expect(play(inner, outer)).toHaveBeenCalledWith(
      [{ transform: "scale(2.02, 1) translate(-102px, 0px)" }, { transform: "none" }],
      { duration: 200, easing: "ease-out" },
    );
  });

  it("does not move for someone who asked for less motion", () => {
    expect(play(outer, inner, true)).not.toHaveBeenCalled();
  });

  it("does not move between folders that share no tile", () => {
    const elsewhere = buildMap([item(null, 50, 7), item(0, 50, 8)], 202, 100);
    expect(play(inner, elsewhere)).not.toHaveBeenCalled();
  });
});
