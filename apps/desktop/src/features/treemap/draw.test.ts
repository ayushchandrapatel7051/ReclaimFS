import { afterEach, expect, it, vi } from "vitest";
import { prepare } from "./draw";

afterEach(() => {
  vi.unstubAllGlobals();
});

it("clears a reused treemap without allocating another canvas buffer on every highlight", () => {
  vi.stubGlobal("CanvasRenderingContext2D", vi.fn());
  const canvas = document.createElement("canvas");
  const context = { setTransform: vi.fn(), clearRect: vi.fn() };
  Object.defineProperty(canvas, "getContext", { value: () => context });
  const width = vi.spyOn(canvas, "width", "set");
  const height = vi.spyOn(canvas, "height", "set");
  prepare(canvas, 600, 400, 2);
  prepare(canvas, 600, 400, 2);
  expect(width).toHaveBeenCalledExactlyOnceWith(1200);
  expect(height).toHaveBeenCalledExactlyOnceWith(800);
  expect(context.clearRect).toHaveBeenCalledWith(0, 0, 1200, 800);
  expect(context.setTransform).toHaveBeenLastCalledWith(2, 0, 0, 2, 0, 0);
  prepare(canvas, 700, 400, 2);
  expect(canvas.width).toBe(1400);
  expect(height).toHaveBeenCalledTimes(1);
});
