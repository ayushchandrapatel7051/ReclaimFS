import { render, screen } from "@testing-library/react";
import { it, expect, vi } from "vitest";
import type { Snapshot } from "@/bindings";
import { Timeline } from "./timeline";

it("uses times on the axis when both ends are on the same day", () => {
  const earlier: Snapshot = {
    id: 1,
    root: "/data",
    takenAt: new Date(2026, 10, 12, 8, 30).getTime() / 1000,
    allocatedBytes: 4096,
    fileCount: 1,
    directoryCount: 1,
    unreadableCount: 0,
    volume: null,
    pinned: false,
  };
  const later = { ...earlier, id: 2, takenAt: earlier.takenAt + 3600, allocatedBytes: 8192 };
  render(<Timeline snapshots={[later, earlier]} pair={{ earlier, later }} onChoose={vi.fn()} />);
  expect(screen.getByText("08:30:00")).toBeVisible();
  expect(screen.getByText("09:30:00")).toBeVisible();
});
