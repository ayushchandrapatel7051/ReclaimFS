import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "@/app";
import type { ComparisonReport, Growth as Entry, History, Snapshot } from "@/bindings";
import { momentOf } from "@/features/history/describe";
import { installBackend } from "@/test/backend";
import { Growth } from "./growth";

const GIB = 1024 ** 3;

function snapshot(id: number, gib: number, unreadableCount = 0): Snapshot {
  return {
    id,
    root: "/data",
    takenAt: 1_790_000_000 + id * 86_400,
    allocatedBytes: gib * GIB,
    fileCount: 1,
    directoryCount: 1,
    unreadableCount,
    volume: null,
    pinned: false,
  };
}

function entry(path: string, gib: number, over: Partial<Entry> = {}): Entry {
  return {
    path,
    kind: "directory",
    bytes: gib * GIB,
    beforeBytes: null,
    afterBytes: null,
    isRest: false,
    exact: true,
    ...over,
  };
}

function compared(over: Partial<ComparisonReport>): ComparisonReport {
  const none = { count: 0, allocatedBytes: 0, files: [] };
  return {
    before: snapshot(1, 10),
    after: snapshot(2, 13),
    grownBytes: 3 * GIB,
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
}

const HISTORY: History = {
  enabled: true,
  current: 2,
  snapshots: [snapshot(2, 13), snapshot(1, 10)],
  problem: null,
};

/** Renders the part with these answers. A string is what a command fails with. */
function shown({
  history = HISTORY,
  comparison = compared({}),
}: {
  history?: History | string;
  comparison?: ComparisonReport | string | Promise<ComparisonReport>;
} = {}) {
  const asked: string[] = [];
  mockIPC((command) => {
    asked.push(command);
    const answer = command === "get_history" ? history : comparison;
    if (typeof answer === "string") {
      // eslint-disable-next-line @typescript-eslint/only-throw-error -- Tauri rejects with a plain object
      throw { code: "history_unavailable", message: answer };
    }
    return answer;
  });
  const onShowChanges = vi.fn<() => void>();
  const { container } = render(<Growth scanId={9} onShowChanges={onShowChanges} />);
  return { container, asked, onShowChanges };
}

const rows = () =>
  within(screen.getByRole("list"))
    .getAllByRole("listitem")
    .map((item) => item.textContent);

describe("growth since the earlier scan", () => {
  const moment = momentOf(snapshot(1, 10));

  it("says how much more there is and what explains most of it", async () => {
    const { onShowChanges } = shown({
      comparison: compared({
        grown: [
          entry("/data/ml-lab/models", 2),
          entry("/data", 0.5, { isRest: true }),
          entry("/data/web-app/target", 0.25),
          entry("/data/cli-tool", 0.125),
        ],
      }),
    });
    expect(await screen.findByText(`3.0 GiB more than on ${moment}.`)).toBeInTheDocument();
    expect(screen.getByRole("list", { name: "What grew most" })).toBeInTheDocument();
    expect(rows()).toEqual([
      "models +2.0 GiB/data/ml-lab",
      "Other things in data +512.0 MiB/",
      "target +256.0 MiB/data/web-app",
    ]);
    await userEvent.click(screen.getByRole("button", { name: "Show changes" }));
    expect(onShowChanges).toHaveBeenCalled();
  });

  const grown = [entry("/data/logs", 1)];
  const shrunk = [entry("/data/backups", 2)];

  it.each([
    ["hardly any growth", 0.1, "What shrank most", "backups −2.0 GiB/data"],
    ["real growth besides", 1, "What grew most", "logs +1.0 GiB/data"],
  ])("explains less space with %s", async (_, grownGib, name, row) => {
    shown({
      comparison: compared({
        after: snapshot(2, 8),
        grownBytes: grownGib * GIB,
        shrunkBytes: 2 * GIB,
        grown,
        shrunk,
      }),
    });
    expect(await screen.findByText(`2.0 GiB less than on ${moment}.`)).toBeInTheDocument();
    expect(screen.getByRole("list", { name })).toBeInTheDocument();
    expect(rows()).toEqual([row]);
  });

  it("says that nothing has changed, and still leads to the changes", async () => {
    shown({ comparison: compared({ after: snapshot(2, 10), grownBytes: 0 }) });
    expect(await screen.findByText(`No change in size since ${moment}.`)).toBeInTheDocument();
    expect(screen.queryByRole("list")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Show changes" })).toBeInTheDocument();
  });

  it.each([
    ["more", 13, 2, 0, `It seems to be 3.0 GiB more than on ${moment}`],
    ["less", 8, 0, 1, `It seems to be 2.0 GiB less than on ${moment}`],
    ["the same", 10, 1, 1, `There seems to be no change in size since ${moment}`],
  ])("is not certain about %s after folders could not be read", async (_, gib, old, now, text) => {
    shown({
      comparison: compared({ before: snapshot(1, 10, old), after: snapshot(2, gib, now) }),
    });
    expect(await screen.findByText(`${text}, but not everything could be read.`)).toBeVisible();
  });

  it.each<[string, Partial<History>]>([
    ["there is no earlier scan", { snapshots: [snapshot(2, 13)] }],
    ["this scan was not saved", { enabled: false, current: null }],
  ])("shows nothing when %s", async (_, over) => {
    const { container, asked } = shown({ history: { ...HISTORY, ...over } });
    await waitFor(() => {
      expect(asked).toEqual(["get_history"]);
    });
    expect(container).toBeEmptyDOMElement();
  });

  it("holds room while the two scans are compared", async () => {
    shown({ comparison: new Promise(() => undefined) });
    expect(await screen.findByText(`Comparing with the scan of ${moment}…`)).toBeInTheDocument();
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });

  it.each<[string, Parameters<typeof shown>[0], string]>([
    [
      "the earlier scans cannot be read",
      { history: "database is locked" },
      "Earlier scans could not be read: database is locked",
    ],
    [
      "the comparison fails",
      { comparison: "database is locked" },
      "The change since the last scan could not be worked out: database is locked",
    ],
    [
      "this scan could not be saved",
      { history: { ...HISTORY, current: null, problem: "the disk is full" } },
      "This scan could not be saved for later comparisons: the disk is full",
    ],
    [
      "the history has a problem although the scan was saved",
      { history: { ...HISTORY, snapshots: [], problem: "database is locked" } },
      "Earlier scans could not be read: database is locked",
    ],
  ])("says in one quiet line that %s", async (_, answers, line) => {
    shown(answers);
    expect(await screen.findByText(line)).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });

  it("is on the overview after a scan and opens the changes", async () => {
    installBackend();
    render(<App />);
    await userEvent.click(screen.getByRole("button", { name: "Scan a folder" }));
    await userEvent.click(await screen.findByRole("button", { name: "Back to overview" }));

    const region = await screen.findByRole("region", { name: "What has changed" });
    expect(await within(region).findByRole("list", { name: "What grew most" })).toBeInTheDocument();
    expect(region).toHaveTextContent("but not everything could be read");
    await userEvent.click(within(region).getByRole("button", { name: "Show changes" }));
    expect(screen.getByRole("tab", { name: "Changes" })).toHaveAttribute("aria-selected", "true");
  });
});
