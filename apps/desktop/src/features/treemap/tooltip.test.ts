import { describe, expect, it } from "vitest";
import { placeTooltip } from "./tooltip";

const size = { width: 100, height: 50 };
const screen = { width: 400, height: 300 };
const around = (x: number, y: number) => ({ x0: x - 10, y0: y - 10, x1: x + 10, y1: y + 20 });

describe("placeTooltip", () => {
  it.each([
    ["right of the pointer", around(50, 50), { left: 60, top: 40 }],
    ["left of it at the right edge", around(380, 50), { left: 270, top: 40 }],
    ["higher at the bottom edge", around(50, 290), { left: 60, top: 242 }],
    [
      "below something as wide as the window",
      { x0: 0, y0: 0, x1: 400, y1: 100 },
      { left: 8, top: 100 },
    ],
    [
      "above it when there is no room below",
      { x0: 0, y0: 200, x1: 400, y1: 300 },
      { left: 8, top: 150 },
    ],
  ])("goes %s", (_, avoid, expected) => {
    expect(placeTooltip(avoid, size, screen)).toEqual(expected);
  });

  it("never covers the pointer and stays in the window", () => {
    for (let x = 0; x <= screen.width; x += 7) {
      for (let y = 0; y <= screen.height; y += 7) {
        const { left, top } = placeTooltip(around(x, y), size, screen);
        const covers = x >= left && x < left + size.width && y >= top && y < top + size.height;
        expect(covers, `at ${String(x)}, ${String(y)}`).toBe(false);
        expect(left >= 0 && left + size.width <= screen.width).toBe(true);
        expect(top >= 0 && top + size.height <= screen.height).toBe(true);
      }
    }
  });
});
