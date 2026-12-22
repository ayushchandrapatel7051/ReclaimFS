import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "@/app";
import type { ScanReport, ScanRoot } from "@/bindings";
import type { FinishedScan } from "@/features/scan/scan";
import { installBackend } from "@/test/backend";
import { file, folder, GIB, mountPoint, unreadableFolder, type Draft } from "@/test/disk";
import { Largest } from "./largest";
import { LastScan } from "./last-scan";

/** Scans the disk and comes back to the overview. */
async function scanned(disk: Draft) {
  installBackend({ disk });
  render(<App />);
  await userEvent.click(screen.getByRole("button", { name: "Scan a folder" }));
  await userEvent.click(await screen.findByRole("button", { name: "Back to overview" }));
  return {
    region: screen.getByRole("region", { name: "Last scan" }),
    largest: screen.getByRole("region", { name: "Largest in the last scan" }),
  };
}

const IN_FOLDER = "Largest items in the folder";
const BELOW = "Largest files, also in folders below";

const names = (list: HTMLElement) =>
  within(list)
    .getAllByRole("listitem")
    .map((item) => item.querySelector("[title]")?.textContent);

describe("last scan on the overview", () => {
  it("shows the five largest items directly inside and the five largest files anywhere", async () => {
    const { region, largest } = await scanned(
      folder("/data", [
        ...[1, 2, 3, 4, 5].map((size) =>
          folder(`folder-${String(size)}`, [file(`file-${String(size)}`, size * GIB)]),
        ),
        file("huge.raw", 20 * GIB),
      ]),
    );
    expect(names(within(largest).getByRole("list", { name: IN_FOLDER }))).toEqual([
      "huge.raw",
      "folder-5",
      "folder-4",
      "folder-3",
      "folder-2",
    ]);
    expect(names(await within(largest).findByRole("list", { name: BELOW }))).toEqual([
      "huge.raw",
      "file-5",
      "file-4",
      "file-3",
      "file-2",
    ]);
    expect(region).toHaveTextContent("Everything could be read.");
    // The invented disk reports 3 GiB that the scan did not find.
    expect(region).toHaveTextContent("The scan did not find 3.0 GiB that is in use on the volume.");
  });

  it("says that a scan was incomplete, with lower limits", async () => {
    const { region, largest } = await scanned(
      folder("/data", [
        folder("home", [unreadableFolder("private", "Permission denied (os error 13)")]),
      ]),
    );
    expect(region).toHaveTextContent("At least");
    expect(region).toHaveTextContent("Incomplete: 1 folder could not be read.");
    const items = within(largest).getByRole("list", { name: IN_FOLDER });
    expect(items).toHaveTextContent("at least 8.0 KiB");
    expect(await within(largest).findByText("No files were found.")).toBeInTheDocument();
  });

  it("leaves out what has no size of its own", async () => {
    const { largest } = await scanned(
      folder("/data", [
        file("backup.tar", GIB, { hardLinked: true }),
        file("same.tar", 0, { hardLinked: true, countedElsewhere: true }),
        mountPoint("usb", { device: "/dev/sdc1", fileSystem: "exfat" }),
      ]),
    );
    expect(names(within(largest).getByRole("list", { name: IN_FOLDER }))).toEqual(["backup.tar"]);
  });

  it("has no list for a folder in which nothing was measured", async () => {
    const usb = mountPoint("usb", { device: "/dev/sdc1", fileSystem: "exfat" });
    const { largest } = await scanned(folder("/data", [usb]));
    expect(largest).toHaveTextContent("The folder is empty, or nothing in it was measured.");
    expect(within(largest).queryByRole("list", { name: IN_FOLDER })).not.toBeInTheDocument();
  });
});

function lastScan(over: Partial<ScanReport> = {}): FinishedScan {
  const report: ScanReport = {
    root: "/data",
    allocatedBytes: 100 * GIB,
    apparentBytes: 100 * GIB,
    fileCount: 1,
    directoryCount: 1,
    complete: true,
    unreadableCount: 0,
    unreadable: [],
    volume: null,
    excludedCount: 0,
    vanishedCount: 0,
    largest: [],
    elapsedMs: 1,
    ...over,
  };
  const root: ScanRoot = { id: 4, path: "/data" };
  return { scanId: 9, root, report, finishedAt: new Date() };
}

function rejectWith(code: string, message: string) {
  mockIPC(() => {
    // eslint-disable-next-line @typescript-eslint/only-throw-error -- Tauri rejects with a plain object
    throw { code, message };
  });
}

describe("last scan", () => {
  const nothing = () => undefined;
  const props = { onOpen: nothing, onShowProjects: nothing, onScan: nothing };

  it("does not mention a gap that is too small to matter", () => {
    rejectWith("scan_failed", "no");
    const volume = { usedBytes: 100 * GIB, missingBytes: GIB / 2 };
    render(
      <LastScan
        scan={lastScan({ volume })}
        onOpen={nothing}
        onShowProjects={nothing}
        onScan={nothing}
      />,
    );
    expect(screen.queryByText(/did not find/)).not.toBeInTheDocument();
  });

  it("shows why the analysis failed, and still opens the result", async () => {
    rejectWith("scan_failed", "out of memory");
    render(<LastScan {...props} scan={lastScan()} />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "What the space is used for could not be worked out. The system reported: out of memory",
    );
    expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open result" })).toBeInTheDocument();
  });

  it("shows why the largest files could not be listed", async () => {
    rejectWith("scan_failed", "out of memory");
    render(<Largest scan={lastScan()} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("out of memory");
    expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
  });

  it("says how much the settings left out", () => {
    rejectWith("scan_failed", "no");
    render(<LastScan {...props} scan={lastScan({ excludedCount: 1234 })} />);
    expect(screen.getByText("Your settings left out 1,234 files and folders.")).toBeInTheDocument();
  });

  it("offers a new scan when the result is gone", async () => {
    rejectWith("unknown_scan", "gone");
    const scan = lastScan();
    const onScan = vi.fn<(root: ScanRoot) => void>();
    render(<LastScan {...props} scan={scan} onScan={onScan} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("no longer in memory");
    expect(screen.queryByRole("button", { name: "Open result" })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Scan it again" }));
    expect(onScan).toHaveBeenCalledWith(scan.root);
  });
});
