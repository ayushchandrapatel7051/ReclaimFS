import { describe, expect, it } from "vitest";
import { formatBytes, formatShare } from "./format";

const KIB = 1024;
const MIB = 1024 * KIB;
const GIB = 1024 * MIB;
const TIB = 1024 * GIB;
const PIB = 1024 * TIB;

describe("formatBytes", () => {
  // The first rows repeat the cases in crates/reclaimfs-cli/src/table.rs. Both must agree.
  it.each([
    [0, "0 B"],
    [1023, "1023 B"],
    [KIB, "1.0 KiB"],
    [1.5 * KIB, "1.5 KiB"],
    [MIB, "1.0 MiB"],
    [500 * GIB, "500.0 GiB"],
    [2 * TIB, "2.0 TiB"],
    [3 * PIB, "3.0 PiB"],
    [Number.MAX_SAFE_INTEGER, "8.0 PiB"],
  ])("formats %d bytes as %s", (bytes, expected) => {
    expect(formatBytes(bytes)).toBe(expected);
  });

  it.each([
    [MIB - 1, "1.0 MiB"],
    [GIB - 1, "1.0 GiB"],
    [TIB - 1, "1.0 TiB"],
    [PIB - 1, "1.0 PiB"],
  ])("moves %d bytes to the next unit instead of printing 1024.0", (bytes, expected) => {
    expect(formatBytes(bytes)).toBe(expected);
  });

  it("rounds to the nearest tenth", () => {
    expect(formatBytes(1.94 * GIB)).toBe("1.9 GiB");
    expect(formatBytes(1.96 * GIB)).toBe("2.0 GiB");
  });
});

describe("formatShare", () => {
  it.each([
    [0, "0%"],
    [1, "<1%"],
    [10, "1%"],
    [495, "50%"],
    [990, "99%"],
    [999, ">99%"],
    [1000, "100%"],
  ])("formats %d of 1000 as %s", (part, expected) => {
    expect(formatShare(part, 1000)).toBe(expected);
  });

  it("reads as 0% when the whole is empty", () => {
    expect(formatShare(0, 0)).toBe("0%");
  });
});
