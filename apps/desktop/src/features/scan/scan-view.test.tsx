import { mockIPC } from "@tauri-apps/api/mocks";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { StrictMode } from "react";
import { describe, expect, it, vi } from "vitest";
import { App } from "@/app";
import type { LargestEntry, ScanEvent, ScanReport, ScanRoot } from "./scan";
import { ScanView } from "./scan-view";

const GIB = 1024 ** 3;
const data: ScanRoot = { id: 1, path: "/data/web-app" };
const other: ScanRoot = { id: 2, path: "/data/ml-lab" };

function entry(name: string, over: Partial<LargestEntry> = {}): LargestEntry {
  return {
    name,
    kind: "directory",
    allocatedBytes: GIB,
    apparentBytes: GIB,
    fileCount: 1,
    complete: true,
    boundary: null,
    ...over,
  };
}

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
    vanishedCount: 0,
    largest: [entry("target", { allocatedBytes: 3 * GIB }), entry("notes.txt", { kind: "file" })],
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
  mock.first.send({ type: "finished", report: report(over) });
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
    expect(screen.getAllByRole("button")).toEqual([button("Cancel")]);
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
  it("shows the space used, the counts and the largest items", async () => {
    await finish();
    expect(title()).toHaveTextContent(/^4\.0 GiB used$/);
    expect(title()).toHaveFocus();
    expect(screen.getByRole("status")).toHaveTextContent("Scan finished. 4.0 GiB used.");
    const main = screen.getByRole("main");
    expect(main).toHaveTextContent("12,345 files in 678 folders");
    expect(main).toHaveTextContent("add up to 3.0 GiB");
    expect(main).toHaveTextContent("took 4.2 seconds");
    expect(main).not.toHaveTextContent("disappeared");
    expect(main).not.toHaveTextContent("could not be read");

    const [folder, file] = screen.getAllByRole("listitem");
    expect(folder).toHaveTextContent("Folder: target/3.0 GiB75%");
    expect(file).toHaveTextContent("File: notes.txt1.0 GiB25%");
    expect(folder?.querySelector<HTMLElement>("[data-share]")?.style.width).toBe("75%");
  });

  it("gives lower limits when folders could not be read", async () => {
    await finish({
      complete: false,
      unreadableCount: 1234,
      unreadable: Array.from({ length: 100 }, (_, index) => ({
        path: `/data/web-app/private-${String(index)}`,
        reason: "Permission denied (os error 13)",
      })),
      largest: [entry("private-0", { complete: false })],
      vanishedCount: 2,
    });
    expect(title()).toHaveTextContent("At least 4.0 GiB used");
    expect(screen.getByRole("status")).toHaveTextContent("At least 4.0 GiB used.");
    const main = screen.getByRole("main");
    expect(main).toHaveTextContent("1,234 folders could not be read, so the real size is larger.");
    expect(main).toHaveTextContent("add up to at least 3.0 GiB");
    expect(main).toHaveTextContent("2 items disappeared while the scan ran.");
    expect(main).toHaveTextContent("And 1,134 more.");

    const details = screen.getByText("Folders and reasons").closest("details");
    expect(details).not.toHaveAttribute("open");
    await userEvent.click(screen.getByText("Folders and reasons"));
    expect(details).toHaveAttribute("open");
    const folders = screen.getByRole("list", { name: "Unreadable folders" });
    expect(within(folders).getAllByRole("listitem")).toHaveLength(100);
    expect(screen.getByRole("list", { name: "Largest items" })).toHaveTextContent(
      "at least 1.0 GiB",
    );
  });

  it("says why an item at a boundary has no size", async () => {
    await finish({
      largest: [
        entry("disk", { boundary: "mountPoint", allocatedBytes: 0 }),
        entry("snapshot", { boundary: "otherFileSystem", allocatedBytes: 0 }),
        entry("skipped", { boundary: "excluded", allocatedBytes: 0 }),
      ],
    });
    const items = screen.getAllByRole("listitem");
    expect(items[0]).toHaveTextContent("Another volume is mounted here");
    expect(items[1]).toHaveTextContent("Another filesystem");
    expect(items[2]).toHaveTextContent("Excluded");
    for (const item of items) {
      expect(item).not.toHaveTextContent(/0 B|%/);
      expect(item.querySelector("[data-share]")).toBeNull();
    }
  });

  it("explains an empty folder", async () => {
    await finish({ largest: [], fileCount: 0, directoryCount: 1 });
    expect(screen.getByText("This folder is empty.")).toBeInTheDocument();
    expect(screen.queryByRole("list")).not.toBeInTheDocument();
  });

  it("does not call a folder empty when it could not be listed", async () => {
    await finish({ largest: [], complete: false, unreadableCount: 1 });
    expect(screen.queryByText("This folder is empty.")).not.toBeInTheDocument();
    expect(screen.getByText("No items in this folder could be listed.")).toBeInTheDocument();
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
    first.send({ type: "finished", report: report() });

    await userEvent.click(button("Scan another folder"));
    expect(button("Scan another folder")).toHaveFocus();
    expect(title()).toHaveTextContent("4.0 GiB used");

    await userEvent.click(button("Scan another folder"));
    await waitFor(() => {
      expect(scans).toHaveLength(2);
    });
    expect(scans[1]?.rootId).toBe(other.id);
    expect(title()).toHaveAccessibleDescription(other.path);
  });

  it("goes back to the volumes with the heading focused", async () => {
    await finish();
    await userEvent.click(button("Back to volumes"));
    expect(await screen.findByText("No volumes found")).toHaveFocus();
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
    expect(button("Back to volumes")).toBeInTheDocument();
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
    return render(<ScanView root={data} onScan={vi.fn()} onClose={vi.fn()} />);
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
    scans[0]?.send({ type: "finished", report: report() });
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
    expect(button("Back to volumes")).toBeInTheDocument();
  });
});
