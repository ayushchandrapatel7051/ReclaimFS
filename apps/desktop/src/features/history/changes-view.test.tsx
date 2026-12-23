import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "@/app";
import type { ComparisonReport, History, Snapshot } from "@/bindings";
import { formatBytes, formatDateTime } from "@/lib/format";
import { installBackend, type BackendOptions } from "@/test/backend";
import { DAY, GIB, inventedDisk, NOW } from "@/test/disk";
import { ChangesView } from "./changes-view";
import { Report } from "./comparison-view";
import { compareFrom, pairOf } from "./pair";
import { sizeAxis } from "./scale";

async function open(options: BackendOptions = {}) {
  installBackend({ disk: inventedDisk(10), ...options });
  render(<App />);
  await userEvent.click(screen.getByRole("button", { name: "Scan a folder" }));
  await userEvent.click(await screen.findByRole("tab", { name: "Changes" }));
}

const moment = (daysAgo: number) => formatDateTime(new Date((NOW - daysAgo * DAY) * 1000));
const earlierSelect = () => screen.getByRole("combobox", { name: "Compare the earlier scan" });
const laterSelect = () => screen.getByRole("combobox", { name: "with the later scan" });
const chosen = (select: HTMLElement) =>
  within(select).getByRole<HTMLOptionElement>("option", {
    selected: true,
  }).textContent;
const headline = (text: RegExp | string) => screen.findByRole("heading", { level: 2, name: text });
const scans = () => within(screen.getByRole("list", { name: "Earlier scans" }));
const rows = () => scans().getAllByRole("listitem");
function row(index: number) {
  const found = rows()[index];
  if (!found) throw new Error(`there is no scan ${String(index)}`);
  return within(found);
}

function snapshot(id: number, days: number, bytes = id * GIB): Snapshot {
  return {
    id,
    root: "/data",
    takenAt: NOW - days * DAY,
    allocatedBytes: bytes,
    fileCount: 10,
    directoryCount: 2,
    unreadableCount: 0,
    volume: null,
    pinned: false,
  };
}
const THREE = [snapshot(3, 0), snapshot(2, 1), snapshot(1, 2)];

describe("the changes of a result", () => {
  it("compares this scan with the one before it", async () => {
    await open();
    expect(await headline(/more than on/)).toHaveTextContent(`more than on ${moment(1)}`);
    expect(chosen(earlierSelect())).toBe(moment(1));
    expect(chosen(laterSelect())).toBe(`${moment(0)} (this scan)`);
    const grown = screen.getByRole("list", { name: "What has grown" });
    expect(grown).toHaveTextContent("ml-lab/models/qwen-7b-q5.gguf · new or small before");
  });

  it("shows every group of a longer time", async () => {
    await open();
    await headline(/more than on/);
    await userEvent.selectOptions(earlierSelect(), moment(20));
    await headline(new RegExp(`than on ${moment(20)}`));
    expect(screen.getByText(/GiB grown, −.* GiB freed/)).toBeInTheDocument();
    for (const name of [
      "What has grown",
      "What has shrunk",
      "New large files",
      "Large files that are gone",
      "Large files that have moved",
      "Fast-growing logs",
    ]) {
      expect(screen.getByRole("list", { name })).toBeInTheDocument();
    }
    expect(screen.getByRole("list", { name: "Fast-growing logs" })).toHaveTextContent("per day");
  });

  it("shows an item in its folder", async () => {
    await open();
    const grown = within(await screen.findByRole("list", { name: "What has grown" }));
    await userEvent.click(
      grown.getByRole("button", { name: "Show qwen-7b-q5.gguf in its folder" }),
    );
    expect(screen.getByRole("tab", { name: "Folders" })).toHaveAttribute("aria-selected", "true");
  });

  it("never lets the earlier scan be the later one", async () => {
    await open();
    await headline(/than on/);
    const offered = (select: HTMLElement) =>
      within(select)
        .getAllByRole("option")
        .map((option) => option.textContent);
    expect(offered(earlierSelect())).not.toContain(`${moment(0)} (this scan)`);
    expect(offered(laterSelect())).not.toContain(moment(62));

    // A later scan that is not after the earlier one moves the earlier one back.
    await userEvent.selectOptions(laterSelect(), moment(20));
    expect(chosen(earlierSelect())).toBe(moment(27));
    expect(await headline(new RegExp(`on ${moment(20)} than on ${moment(27)}`))).toBeVisible();

    // An earlier scan that is not before the later one moves the later one to this scan.
    await userEvent.selectOptions(earlierSelect(), moment(5));
    expect(chosen(laterSelect())).toBe(`${moment(0)} (this scan)`);
  });

  it("compares from the point that is chosen with the keyboard", async () => {
    await open();
    await headline(/than on/);
    const chart = screen.getByRole("listbox", { name: "Disk space over time" });
    chart.focus();
    await userEvent.keyboard("{ArrowLeft}{ArrowLeft}");
    expect(chosen(earlierSelect())).toBe(moment(1));
    await userEvent.keyboard("{Enter}");
    expect(chosen(earlierSelect())).toBe(moment(3));
    expect(within(chart).getByRole("option", { selected: true })).toHaveAccessibleName(
      new RegExp(`^${moment(3)}, at least .* GiB$`),
    );
  });

  it("keeps a scan and lets it go again", async () => {
    await open();
    await headline(/than on/);
    const keep = row(0).getByRole("button", { name: "Keep this scan" });
    expect(keep).toHaveAttribute("aria-pressed", "false");
    await userEvent.click(keep);
    expect(keep).toHaveAttribute("aria-pressed", "true");
    await userEvent.click(keep);
    expect(keep).toHaveAttribute("aria-pressed", "false");
  });

  it("asks once more before a record is removed, and then compares with another scan", async () => {
    await open();
    await headline(/than on/);
    const second = () => row(1);
    await userEvent.click(second().getByRole("button", { name: "Remove" }));
    expect(rows()[1]).toHaveTextContent("Remove the record of this scan? No file is deleted");
    expect(second().getByRole("button", { name: "Cancel" })).toHaveFocus();
    await userEvent.click(second().getByRole("button", { name: "Cancel" }));
    expect(second().getByRole("button", { name: "Remove" })).toHaveFocus();
    expect(rows()).toHaveLength(13);

    await userEvent.click(second().getByRole("button", { name: "Remove" }));
    await userEvent.click(second().getByRole("button", { name: "Remove record" }));
    expect(rows()).toHaveLength(12);
    expect(chosen(earlierSelect())).toBe(moment(2));
    expect(second().getByRole("button", { name: "Remove" })).toHaveFocus();
  });

  it("moves the focus to the heading when the last record is removed", async () => {
    await open({ earlier: 0 });
    await screen.findByRole("list", { name: "Earlier scans" });
    await userEvent.click(screen.getByRole("button", { name: "Remove" }));
    await userEvent.click(screen.getByRole("button", { name: "Remove record" }));
    expect(screen.getByRole("heading", { name: "Earlier scans" })).toHaveFocus();
    expect(screen.getByRole("tabpanel")).toHaveTextContent("No scan of this folder is saved.");
  });

  it("says why a record could not be removed", async () => {
    await open({
      failing: { remove_snapshot: { code: "unknown_snapshot", message: "there is none" } },
    });
    await headline(/than on/);
    await userEvent.click(row(0).getByRole("button", { name: "Remove" }));
    await userEvent.click(screen.getByRole("button", { name: "Remove record" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The scan could not be removed. The system reported: there is none",
    );
  });

  it("says that the next scan will show what has changed", async () => {
    await open({ earlier: 0 });
    expect(await screen.findByText(/This is the only saved scan/)).toHaveTextContent(
      "The next scan will show what has changed.",
    );
    expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument();
  });

  it("says where to turn on saving", async () => {
    await open({ earlier: 0, settings: { exclude: [], keep: [], snapshots: false } });
    expect(await screen.findByText(/Scans are not being saved/)).toHaveTextContent("in Settings");
  });

  it("can be asked again after the history could not be read", async () => {
    await open({ failing: { get_history: { code: "scan_failed", message: "broken" } } });
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The earlier scans could not be read.",
    );
    expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
  });

  it("says so when two scans cannot be compared", async () => {
    await open({ failing: { compare_snapshots: { code: "scan_failed", message: "broken" } } });
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The two scans could not be compared.",
    );
  });
});

describe("states of the history", () => {
  const view = (history: History | null) => (
    <ChangesView
      scanId={1}
      history={history}
      error={null}
      onRetry={vi.fn()}
      onHistory={vi.fn()}
      onShow={vi.fn()}
    />
  );

  it("waits for the history", () => {
    render(view(null));
    expect(screen.getByRole("status")).toHaveTextContent("Reading earlier scans…");
  });

  it("reports a problem, and then does not promise anything", () => {
    render(view({ enabled: true, current: null, snapshots: [], problem: "the disk is full" }));
    expect(screen.getByText(/the disk is full/)).toBeInTheDocument();
    expect(screen.queryByText(/next scan/)).not.toBeInTheDocument();
  });
});

describe("a comparison", () => {
  const report = (over: Partial<ComparisonReport> = {}): ComparisonReport => {
    const none = { count: 0, allocatedBytes: 0, files: [] };
    return {
      before: snapshot(1, 1, GIB),
      after: snapshot(2, 0, GIB),
      grownBytes: 0,
      shrunkBytes: 0,
      grown: [],
      shrunk: [],
      newFiles: none,
      deletedFiles: none,
      movedFiles: [],
      movedCount: 0,
      growingLogs: [],
      grownPlaces: [],
      shrunkPlaces: [],
      newPlaces: [],
      movedPlaces: [],
      logPlaces: [],
      ...over,
    };
  };

  it("says in one sentence that nothing changed", () => {
    render(<Report report={report()} current={2} onShow={vi.fn()} />);
    expect(screen.getByRole("heading")).toHaveTextContent(`The same size as on ${moment(1)}`);
    expect(screen.getByText("No recorded size has changed between these two scans.")).toBeVisible();
    expect(screen.queryByRole("list")).not.toBeInTheDocument();
  });

  it("says how large a log was only if that is known and tells something", () => {
    const log = { path: "/data/app.log", bytesPerDay: 40 * 1024 ** 2 };
    const growingLogs = [
      { ...log, beforeBytes: GIB, afterBytes: 2 * GIB },
      { ...log, beforeBytes: 2 * GIB, afterBytes: 2 * GIB + 1024 },
      { ...log, beforeBytes: null, afterBytes: 2 * GIB },
    ];
    render(
      <Report
        report={report({ growingLogs, logPlaces: [null, null, null] })}
        current={2}
        onShow={vi.fn()}
      />,
    );
    const [known, same, unknown] = screen.getAllByRole("listitem");
    expect(known).toHaveTextContent("1.0 GiB before, 2.0 GiB now");
    expect(same).toHaveTextContent("2.0 GiB now");
    expect(same).not.toHaveTextContent("before");
    expect(known).not.toHaveTextContent("at least");
    expect(unknown).toHaveTextContent("at least 40.0 MiB per day");
    expect(unknown).toHaveTextContent("2.0 GiB now, new or small before");
  });

  it("marks the rest of a folder and what may not be a real change", () => {
    const row = {
      path: "/data/web-app",
      kind: "directory" as const,
      bytes: GIB,
      beforeBytes: GIB,
      afterBytes: 2 * GIB,
      isRest: true,
      exact: false,
    };
    render(
      <Report
        report={report({ grownBytes: 2 * GIB, grown: [row], grownPlaces: [null] })}
        current={2}
        onShow={vi.fn()}
      />,
    );
    const item = screen.getByRole("listitem");
    expect(item).toHaveTextContent("web-app · the rest of this folder");
    expect(item).toHaveTextContent("50% of what has grown");
    expect(item).toHaveTextContent("so this may not be a real change");
    // Without a place in the result there is nothing to show.
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });

  it("lists ten files at first and the rest when asked", async () => {
    const files = Array.from({ length: 12 }, (_, index) => ({
      path: `/data/ml-lab/step-${String(index)}.pt`,
      allocatedBytes: GIB,
      modified: NOW,
    }));
    render(
      <Report
        report={report({ newFiles: { count: 15, allocatedBytes: 15 * GIB, files } })}
        current={2}
        onShow={vi.fn()}
      />,
    );
    const user = userEvent.setup();
    expect(screen.getAllByRole("listitem")).toHaveLength(10);
    expect(screen.queryByText(/not listed/)).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Show 2 more" }));
    expect(screen.getAllByRole("listitem")).toHaveLength(12);
    expect(screen.getByText("3 more are not listed.")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Show fewer" }));
    expect(screen.getAllByRole("listitem")).toHaveLength(10);
  });

  it("says how many more files there are than are listed", () => {
    const file = { path: "/data/ml-lab/a.bin", allocatedBytes: GIB, modified: NOW };
    render(
      <Report
        report={report({ newFiles: { count: 3, allocatedBytes: 3 * GIB, files: [file] } })}
        current={2}
        onShow={vi.fn()}
      />,
    );
    expect(screen.getByText("2 more are not listed.")).toBeInTheDocument();
  });
});

describe("the two scans", () => {
  const ids = (pair: ReturnType<typeof pairOf>) => pair && [pair.earlier.id, pair.later.id];

  it.each([
    ["the usual one", THREE, 3, { earlier: null, later: null }, [2, 3]],
    ["without this scan among them", THREE, null, { earlier: null, later: null }, [2, 3]],
    ["a chosen one", THREE, 3, { earlier: 1, later: 2 }, [1, 2]],
    ["a removed one", THREE, 3, { earlier: 9, later: 9 }, [2, 3]],
    ["this scan as the oldest", THREE, 1, { earlier: null, later: null }, [2, 3]],
    ["one scan only", [snapshot(1, 0)], 1, { earlier: null, later: null }, null],
    ["no scan", [], null, { earlier: null, later: null }, null],
  ])("are right for %s", (_, snapshots, current, choice, expected) => {
    expect(ids(pairOf(snapshots, current, choice))).toEqual(expected);
  });

  it("compares the newest with the one before it when its point is chosen", () => {
    const pair = pairOf(THREE, 3, { earlier: 1, later: 2 });
    if (!pair) throw new Error("two scans");
    expect(ids(pairOf(THREE, 3, compareFrom(THREE, pair, 3)))).toEqual([2, 3]);
  });
});

describe("the size axis", () => {
  it.each([
    ["a change of 1%", [100 * GIB, 101 * GIB]],
    ["a large change", [10 * GIB, 90 * GIB]],
    ["no change", [5 * GIB, 5 * GIB]],
    ["an empty folder", [0, 0]],
    ["a few bytes", [4096, 8192]],
    ["a step over a whole unit", [1.0 * GIB, 1.5 * GIB]],
    ["a size just below a whole unit", [900 * 1024 ** 2, 980 * 1024 ** 2]],
  ])("holds %s between round numbers of one unit", (_, sizes) => {
    const { min, max, ticks, unit } = sizeAxis(sizes);
    const labels = ticks.map((tick) => formatBytes(tick, unit).split(" "));
    expect(new Set(labels.map(([, name]) => name)).size).toBe(1);
    labels.forEach(([number], index) => {
      expect(Number(number) * unit).toBeCloseTo(ticks[index] ?? NaN, 0);
    });
    expect(min).toBeGreaterThanOrEqual(0);
    expect(min).toBeLessThanOrEqual(Math.min(...sizes));
    expect(max).toBeGreaterThanOrEqual(Math.max(...sizes));
    expect(ticks.length).toBeGreaterThanOrEqual(2);
    expect(ticks.length).toBeLessThanOrEqual(7);
  });

  it("does not make a small change look large", () => {
    const { min, max } = sizeAxis([100 * GIB, 101 * GIB]);
    expect(GIB / (max - min)).toBeLessThanOrEqual(0.05);
  });
});
