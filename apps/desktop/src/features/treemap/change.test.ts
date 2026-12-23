import { describe, expect, it } from "vitest";
import type { Change } from "@/bindings";
import { stepOf } from "./change";

const MIB = 1024 * 1024;
const GIB = 1024 * MIB;
const known = (bytes: number): Change => ({ type: "known", bytes, exact: true });

/** The map is of a folder of 100 GiB. */
const step = (change: Change | null, bytes: number) => stepOf(change, bytes, 100 * GIB);

describe("the step of a change", () => {
  it.each([
    ["nothing changed", 0, 10 * GIB, "same"],
    ["less than is recorded changed", MIB - 1, 2 * MIB, "same"],
    ["a huge folder barely grew", 0.5 * GIB, 80 * GIB, "same"],
    ["a huge folder grew by 2% of it and of the map", 2 * GIB, 80 * GIB, "grown"],
    ["a huge folder grew by many gigabytes", 6 * GIB, 80 * GIB, "grownMuch"],
    ["a small folder doubled", 50 * MIB, 100 * MIB, "grown"],
    ["a folder doubled that is a part of the map", 2 * GIB, 4 * GIB, "grownMuch"],
    ["a folder lost a tenth", -GIB, 9 * GIB, "shrunk"],
    ["a folder lost half", -5 * GIB, 5 * GIB, "shrunkMuch"],
  ] as const)("is told apart when %s", (_, change, bytes, expected) => {
    expect(step(known(change), bytes)).toBe(expected);
  });

  it.each([
    [{ type: "new" }, "new"],
    [{ type: "small" }, "unknown"],
    [null, "unknown"],
  ] as const)("is its own for %o", (change, expected) => {
    expect(step(change, GIB)).toBe(expected);
  });
});
