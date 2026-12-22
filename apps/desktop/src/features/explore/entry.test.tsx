import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { EntryIcon, reasonWithoutSize } from "./entry";

const measured = { boundary: null, mounted: null, countedElsewhere: false };

describe("reasonWithoutSize", () => {
  it("is nothing for an entry that was measured", () => {
    expect(reasonWithoutSize(measured)).toBeNull();
  });

  it("names the volume behind a mount point if it is known", () => {
    const mounted = { device: "/dev/sdb1", fileSystem: "ext4" };
    const at = { ...measured, boundary: "mountPoint" } as const;
    expect(reasonWithoutSize({ ...at, mounted })).toBe("Another volume: /dev/sdb1, ext4");
    expect(reasonWithoutSize(at)).toBe("Another volume");
  });

  it("explains every other case", () => {
    expect(reasonWithoutSize({ ...measured, boundary: "otherFileSystem" })).toBe(
      "Another filesystem",
    );
    expect(reasonWithoutSize({ ...measured, boundary: "excluded" })).toBe("Excluded");
    expect(reasonWithoutSize({ ...measured, countedElsewhere: true })).toBe(
      "Counted at another name",
    );
  });
});

it("tells a screen reader what an entry is", () => {
  render(<EntryIcon kind="symlink" />);
  expect(screen.getByText("Link:")).toBeInTheDocument();
});
