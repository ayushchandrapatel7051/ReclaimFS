import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "@/app";
import type { ScanRoot } from "@/bindings";
import { momentOf } from "@/features/history/describe";
import * as history from "@/features/history/history";
import { installBackend, SCANNED, type BackendOptions } from "@/test/backend";
import { ScannedFolders } from "./scanned-folders";

const NEW_USERS = /^Scan a folder to see/;
const folders = () => screen.findByRole("list", { name: "Scanned before" });

function open(options?: BackendOptions) {
  installBackend(options);
  render(<App />);
}

describe("folders scanned before", () => {
  it("lists five with the time and size, and calls an incomplete size a lower limit", async () => {
    open({ scanned: SCANNED });
    const items = within(await folders()).getAllByRole("listitem");
    expect(items).toHaveLength(5);
    const [first, second] = SCANNED.map(({ snapshot }) => momentOf(snapshot));
    expect(items[0]).toHaveTextContent(`/data58.0 GiB on ${String(first)}`);
    expect(items[1]).toHaveTextContent(`at least 4.5 GiB on ${String(second)}`);
    expect(screen.queryByText(NEW_USERS)).not.toBeInTheDocument();
  });

  it("scans one of them again", async () => {
    const onScan = vi.fn<(root: ScanRoot) => void>();
    render(<ScannedFolders folders={SCANNED.slice(0, 2)} onScan={onScan} />);
    await userEvent.click(
      screen.getByRole("button", { name: "Scan again: /home/user/projects/web-app" }),
    );
    expect(onScan).toHaveBeenCalledWith(SCANNED[1]?.root);
  });

  it.each<[string, BackendOptions]>([
    ["there are none", { earlier: 0 }],
    [
      "they cannot be listed",
      { failing: { list_scanned_folders: { code: "history_unavailable", message: "locked" } } },
    ],
  ])("leaves the overview as it was when %s", async (_, options) => {
    open(options);
    expect(await screen.findByRole("list", { name: "Volumes" })).toBeInTheDocument();
    expect(screen.getByText(NEW_USERS)).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Scanned before" })).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("does not hold back the volumes", async () => {
    vi.spyOn(history, "listScannedFolders").mockReturnValue(new Promise(() => undefined));
    open();
    expect(await screen.findByRole("list", { name: "Volumes" })).toBeInTheDocument();
    vi.restoreAllMocks();
  });

  it("gives way to the last scan once there is a result", async () => {
    open();
    await folders();
    await userEvent.click(screen.getByRole("button", { name: "Scan again: /data" }));
    await userEvent.click(await screen.findByRole("button", { name: "Back to overview" }));
    expect(screen.getByRole("region", { name: "Last scan" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Scanned before" })).not.toBeInTheDocument();
  });
});
