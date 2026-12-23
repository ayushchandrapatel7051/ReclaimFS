import { describe, expect, it } from "vitest";
import {
  formatBytes,
  formatCount,
  formatDate,
  formatDuration,
  formatQuantity,
  formatShare,
  formatSize,
  formatTime,
  lastPart,
  visible,
} from "./format";

const KIB = 1024;
const MIB = 1024 * KIB;
const GIB = 1024 * MIB;
const TIB = 1024 * GIB;
const PIB = 1024 * TIB;

describe("formatBytes", () => {
  // The first rows repeat the cases in crates/reclaimfs-cli/src/format.rs. Both must agree.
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

  it("uses the unit of another size if asked to", () => {
    expect(formatBytes(0.8 * GIB, GIB)).toBe("0.8 GiB");
    expect(formatBytes(1100 * MIB, MIB)).toBe("1100.0 MiB");
    expect(formatBytes(0, GIB)).toBe("0.0 GiB");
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

describe("formatCount and formatQuantity", () => {
  it("separates thousands", () => {
    expect(formatCount(1234567)).toBe("1,234,567");
  });

  it("uses the singular for one thing only", () => {
    expect(formatQuantity(0, "file")).toBe("0 files");
    expect(formatQuantity(1, "file")).toBe("1 file");
    expect(formatQuantity(2000, "file")).toBe("2,000 files");
  });
});

describe("formatDuration", () => {
  it.each([
    [0, "less than a second"],
    [999, "less than a second"],
    [1000, "1 second"],
    [4240, "4.2 seconds"],
    [9960, "10 seconds"],
    [59_400, "59 seconds"],
    [59_600, "1 minute"],
    [125_000, "2 minutes 5 seconds"],
  ])("formats %d ms as %s", (milliseconds, expected) => {
    expect(formatDuration(milliseconds)).toBe(expected);
  });
});

describe("formatSize", () => {
  it("says when a size is a lower limit", () => {
    expect(formatSize(MIB, true)).toBe("1.0 MiB");
    expect(formatSize(MIB, false)).toBe("at least 1.0 MiB");
  });
});

describe("formatDate", () => {
  it("writes the month as a word", () => {
    expect(formatDate(Date.UTC(2026, 11, 22, 12) / 1000)).toBe("22 Dec 2026");
  });
});

describe("formatTime", () => {
  it("counts to 24 hours, with seconds", () => {
    expect(formatTime(new Date(2026, 11, 22, 14, 5, 9))).toBe("14:05:09");
  });
});

describe("lastPart", () => {
  it.each([
    ["/data/web-app", "web-app"],
    ["web-app", "web-app"],
    ["/", "/"],
  ])("shortens %s to %s", (path, expected) => {
    expect(lastPart(path)).toBe(expected);
  });
});

describe("visible", () => {
  it("shows characters that would make a name look like another one", () => {
    expect(visible("photo\u202egpj.sh")).toBe("photo\\u{202e}gpj.sh");
    expect(visible("two\nlines\u200b")).toBe("two\\u{a}lines\\u{200b}");
  });

  it.each(["каталог", "मेरी\u200dफ़ाइल", "می\u200cخواهم", "👩\u200d💻", "a b.txt"])(
    "leaves %s as it is",
    (name) => {
      expect(visible(name)).toBe(name);
    },
  );
});
