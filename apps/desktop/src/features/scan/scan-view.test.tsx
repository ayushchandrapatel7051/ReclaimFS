import { mockIPC } from "@tauri-apps/api/mocks";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { StrictMode } from "react";
import { describe, expect, it, vi } from "vitest";
import { App } from "@/app";
import type { ScanEvent, ScanReport, ScanRoot } from "@/bindings";
import { ScanView } from "./scan-view";

// The list and the map have tests of their own.
vi.mock("@/features/explore/explore-view", () => ({ ExploreView: () => null }));

const GIB = 1024 ** 3;
const data: ScanRoot = { id: 1, path: "/data/web-app" };
const other: ScanRoot = { id: 2, path: "/data/ml-lab" };

function report(over: Partial<ScanReport> = {}): ScanReport {
  return {
    root: "/data/web-app",
    allocatedBytes: 4 * GIB,
    apparentBytes: 3 * GIB,
    fileCount: 12345,
    directoryCount: 678,
    complete: true,
    unreadableCount: 0,
    unreadable: [],
    volume: null,
    excludedCount: 0,
    vanishedCount: 0,
    largest: [],
    elapsedMs: 4200,
    ...over,
  };
}

interface Started {
  rootId: number;
  send: (event: ScanEvent) => void;
}

/** A backend whose scans do nothing until the test sends their events. */
function backend({
  picks = [data] as (ScanRoot | null)[],
  start = (id: number): Promise<number> => Promise.resolve(id),
} = {}) {
  const scans: Started[] = [];
  const cancelled = vi.fn<(scanId: number) => void>();
  mockIPC((command, payload) => {
    const args = payload as Record<string, unknown>;
    switch (command) {
      case "list_volumes":
        return [];
      case "pick_root":
        return picks.shift() ?? null;
      case "start_scan": {
        const channel = args.onEvent as { onmessage: (event: ScanEvent) => void };
        scans.push({
          rootId: args.rootId as number,
          send: (event) => {
            act(() => {
              channel.onmessage(event);
            });
          },
        });
        return start(100 + scans.length);
      }
      // The overview asks for these after a scan. Its own tests check what it shows.
      case "get_analysis":
        return new Promise(() => undefined);
      case "list_large_files":
        return { count: 0, allocatedBytes: 0, files: [] };
      case "cancel_scan":
        cancelled(args.scanId as number);
        return null;
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });
  return { scans, cancelled };
}

const title = () => screen.getByRole("heading", { level: 1 });
const button = (name: string) => screen.getByRole("button", { name });
const progressbar = () => screen.getByRole("progressbar", { name: "Scan progress" });
const progress = (fraction: number | null, entries = 1234): ScanEvent => ({
  type: "progress",
  entries,
  allocatedBytes: 2 * GIB,
  currentDirectory: "/data/web-app/node_modules",
  fraction,
});

/** Opens the app, picks a folder and waits for the scan to start. */
async function scan(options?: Parameters<typeof backend>[0]) {
  const mock = backend(options);
  render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
  await userEvent.click(button("Scan a folder"));
  await waitFor(() => {
    expect(mock.scans).toHaveLength(1);
  });
  const [first] = mock.scans;
  if (!first) throw new Error("no scan started");
  return { ...mock, first };
}

async function finish(over?: Partial<ScanReport>) {
  const mock = await scan();
  mock.first.send({ type: "finished", scanId: 1, report: report(over) });
  return mock;
}

describe("picking a folder", () => {
  it("does nothing when the dialog is closed", async () => {
    const { scans } = backend({ picks: [null] });
    render(<App />);
    await userEvent.click(button("Scan a folder"));

    expect(await screen.findByText("No volumes found")).toBeInTheDocument();
    expect(button("Scan a folder")).toHaveFocus();
    expect(scans).toHaveLength(0);
  });

  it("shows why the dialog failed", async () => {
    mockIPC((command) => {
      if (command === "list_volumes") return [];
      // eslint-disable-next-line @typescript-eslint/only-throw-error -- Tauri rejects with a plain object
      throw { code: "scan_failed", message: "no dialog available" };
    });
    render(<App />);
    await userEvent.click(button("Scan a folder"));
    expect(await screen.findByRole("alert")).toHaveTextContent("no dialog available");
  });

  it("starts exactly one scan in StrictMode", async () => {
    const { scans, cancelled } = await scan();
    await act(() => Promise.resolve());
    expect(scans).toHaveLength(1);
    expect(scans[0]?.rootId).toBe(data.id);
    expect(cancelled).not.toHaveBeenCalled();
  });
});

describe("scanning", () => {
  it("starts with the heading focused and no invented figures", async () => {
    await scan();
    expect(title()).toHaveTextContent("Scanning folder…");
    expect(title()).toHaveFocus();
    expect(title()).toHaveAccessibleDescription(data.path);
    expect(progressbar()).not.toHaveAttribute("aria-valuenow");
    expect(screen.getByText("Starting…")).toBeInTheDocument();
    expect(screen.queryByText(/0 B/)).not.toBeInTheDocument();
    expect(screen.getAllByRole("button").filter((one) => !one.hasAttribute("disabled"))).toEqual([
      button("Cancel"),
    ]);
  });

  it("shows progress without a known share", async () => {
    const { first } = await scan();
    first.send(progress(null));
    expect(progressbar()).not.toHaveAttribute("aria-valuenow");
    expect(screen.getByRole("main")).toHaveTextContent("1,234 items found");
    expect(screen.getByRole("main")).toHaveTextContent("2.0 GiB used so far");
    expect(screen.getByText("/data/web-app/node_modules")).toBeInTheDocument();
    // Progress is not announced.
    expect(screen.getByRole("status")).toBeEmptyDOMElement();
  });

  it("shows a known share, rounded down", async () => {
    const { first } = await scan();
    first.send(progress(0.999));
    expect(progressbar()).toHaveAttribute("aria-valuenow", "99");
    expect(screen.getByRole("main")).toHaveTextContent("99%");
  });
});

describe("finished", () => {
  it("opens the result with the space used and announces it", async () => {
    await finish();
    expect(title()).toHaveTextContent("Folders");
    expect(screen.getByText("4.0 GiB used")).toBeVisible();
    expect(title()).toHaveFocus();
    expect(title()).toHaveAccessibleDescription(data.path);
    expect(screen.getByRole("status")).toHaveTextContent("Scan finished. 4.0 GiB used.");
    expect(screen.getByRole("main")).toHaveTextContent("12,345 files in 678 folders");
    expect(screen.getByRole("main")).not.toHaveTextContent("could not be read");
  });

  it("gives lower limits when folders could not be read", async () => {
    await finish({ complete: false, unreadableCount: 1234 });
    expect(screen.getByText("At least 4.0 GiB used")).toBeVisible();
    expect(screen.getByRole("status")).toHaveTextContent("At least 4.0 GiB used.");
    expect(button("1,234 folders could not be read")).toBeInTheDocument();
  });

  it("scans the same folder again, deaf to the old scan", async () => {
    const { scans, first, cancelled } = await finish();
    await userEvent.click(button("Scan again"));
    await waitFor(() => {
      expect(scans).toHaveLength(2);
    });
    expect(scans[1]?.rootId).toBe(data.id);
    expect(title()).toHaveFocus();

    first.send(progress(0.5, 999));
    first.send({ type: "cancelled" });
    expect(title()).toHaveTextContent("Scanning folder…");
    expect(screen.getByText("Starting…")).toBeInTheDocument();
    expect(cancelled).not.toHaveBeenCalled();
  });

  it("scans another folder", async () => {
    const { scans, first } = await scan({ picks: [data, null, other] });
    first.send({ type: "finished", scanId: 1, report: report() });

    await userEvent.click(button("Scan another folder"));
    expect(button("Scan another folder")).toHaveFocus();
    expect(screen.getByText("4.0 GiB used")).toBeVisible();

    await userEvent.click(button("Scan another folder"));
    await waitFor(() => {
      expect(scans).toHaveLength(2);
    });
    expect(scans[1]?.rootId).toBe(other.id);
    expect(title()).toHaveAccessibleDescription(other.path);
  });
});

describe("the last result", () => {
  const openResult = () => screen.queryByRole("button", { name: "Open result" });
  const lastScan = () => screen.getByRole("region", { name: "Last scan" });

  it("invites to a first scan when there is none", () => {
    backend();
    render(<App />);
    expect(lastScan()).toHaveTextContent("Scan a folder to see");
    expect(openResult()).not.toBeInTheDocument();
  });

  it("stays on the overview and opens again without a new scan", async () => {
    const { scans } = await finish();
    await userEvent.click(button("Back to overview"));
    expect(title()).toHaveFocus();
    expect(lastScan()).toHaveTextContent("4.0 GiB used");
    expect(lastScan()).toHaveTextContent(data.path);

    await userEvent.click(button("Open result"));
    expect(screen.getByText("4.0 GiB used")).toBeVisible();
    expect(title()).toHaveFocus();
    // Nothing is announced for a result that is not new.
    expect(screen.getByRole("status")).toBeEmptyDOMElement();
    expect(scans).toHaveLength(1);
  });

  it.each<[string, ScanEvent]>([
    ["cancelled", { type: "cancelled" }],
    ["failed", { type: "failed", error: { code: "scan_failed", message: "no" } }],
  ])("is kept when a new scan is %s", async (_, end) => {
    const { scans } = await finish();
    await userEvent.click(button("Scan again"));
    await waitFor(() => {
      expect(scans).toHaveLength(2);
    });
    scans[1]?.send(end);
    await userEvent.click(button("Back to overview"));
    await userEvent.click(button("Open result"));
    expect(screen.getByText("4.0 GiB used")).toBeVisible();
  });

  it("is replaced when a newer scan finishes", async () => {
    const { scans } = await finish();
    await userEvent.click(button("Scan again"));
    await waitFor(() => {
      expect(scans).toHaveLength(2);
    });
    scans[1]?.send({
      type: "finished",
      scanId: 2,
      report: report({ allocatedBytes: 6 * GIB }),
    });
    await userEvent.click(button("Back to overview"));
    expect(lastScan()).toHaveTextContent("6.0 GiB used");
    expect(lastScan()).not.toHaveTextContent("4.0 GiB used");
  });
});

describe("cancelling", () => {
  it("cancels by keyboard and reports it when the scan has stopped", async () => {
    const { first, cancelled } = await scan();
    await act(() => Promise.resolve());
    await userEvent.tab();
    expect(button("Cancel")).toHaveFocus();
    await userEvent.keyboard("{Enter}{Enter}");

    expect(cancelled.mock.calls).toEqual([[101]]);
    expect(title()).toHaveTextContent("Cancelling the scan…");
    expect(button("Cancel")).toHaveFocus();

    first.send({ type: "cancelled" });
    expect(title()).toHaveTextContent("Scan cancelled");
    expect(title()).toHaveFocus();
    expect(screen.getByRole("status")).toHaveTextContent("Scan cancelled.");
    expect(button("Scan again")).toBeInTheDocument();
    expect(button("Back to overview")).toBeInTheDocument();
  });

  it("cancels once the id arrives if the user was faster", async () => {
    let resolve: (id: number) => void = () => undefined;
    const { cancelled } = await scan({
      start: () => new Promise<number>((done) => (resolve = done)),
    });
    await userEvent.click(button("Cancel"));
    expect(cancelled).not.toHaveBeenCalled();

    await act(() => {
      resolve(7);
      return Promise.resolve();
    });
    expect(cancelled.mock.calls).toEqual([[7]]);
  });
});

describe("leaving during a scan", () => {
  function open() {
    return render(
      <ScanView
        root={data}
        onScan={vi.fn()}
        onFinished={vi.fn()}
        onCancelled={vi.fn()}
        onClose={vi.fn()}
      />,
    );
  }

  it("cancels the scan", async () => {
    const { scans, cancelled } = backend();
    const view = open();
    await waitFor(() => {
      expect(scans).toHaveLength(1);
    });
    await act(() => Promise.resolve());
    view.unmount();
    expect(cancelled.mock.calls).toEqual([[101]]);
  });

  it("cancels a scan whose id arrives afterwards", async () => {
    let resolve: (id: number) => void = () => undefined;
    const { scans, cancelled } = backend({
      start: () => new Promise<number>((done) => (resolve = done)),
    });
    const view = open();
    await waitFor(() => {
      expect(scans).toHaveLength(1);
    });
    view.unmount();
    resolve(7);
    await waitFor(() => {
      expect(cancelled.mock.calls).toEqual([[7]]);
    });
  });

  it("does not cancel a scan that already ended", async () => {
    const { scans, cancelled } = backend();
    const view = open();
    await waitFor(() => {
      expect(scans).toHaveLength(1);
    });
    scans[0]?.send({ type: "finished", scanId: 1, report: report() });
    await act(() => Promise.resolve());
    view.unmount();
    expect(cancelled).not.toHaveBeenCalled();
  });
});

describe("failure", () => {
  it("explains a scan that is still running", async () => {
    await scan({
      start: () =>
        // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors -- Tauri rejects with a plain object
        Promise.reject({ code: "scan_already_running", message: "busy" }),
    });
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "A scan of the same volume is still running.",
    );
    expect(title()).toHaveTextContent("Scan not started");
    expect(title()).toHaveFocus();
    expect(button("Scan again")).toBeInTheDocument();
  });

  it("shows the message of a failure during the scan", async () => {
    const { first } = await scan();
    first.send(progress(null));
    first.send({ type: "failed", error: { code: "root_unavailable", message: "not permitted" } });
    expect(screen.getByRole("alert")).toHaveTextContent("The system reported: not permitted");
    expect(title()).toHaveTextContent("Scan failed");
    expect(title()).toHaveFocus();
    expect(screen.queryByRole("progressbar")).not.toBeInTheDocument();
    expect(button("Back to overview")).toBeInTheDocument();
  });

  it("says that nothing was scanned when the settings cannot be read", async () => {
    const message = "config.toml, line 3: expected a string";
    await scan({
      start: () =>
        // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors -- Tauri rejects with a plain object
        Promise.reject({ code: "settings_unreadable", message }),
    });
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Nothing was scanned, because");
    expect(alert).toHaveTextContent(message);
    expect(title()).toHaveTextContent("Scan not started");
  });
});
