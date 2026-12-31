import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { App } from "@/app";
import type { Drive, Listing } from "@/bindings";
import { installBackend } from "@/test/backend";
import { file, folder } from "@/test/disk";
import * as volume from "./volume";

const drives = () => screen.getByRole("button", { name: "Disks & drives" });

it("uses the id of the selected disk for both browsing and scanning, even with identical display names", async () => {
  const disks: Drive[] = [42, 87].map((id) => ({
    mountId: id + 10,
    disk: null,
    diskMountPoint: null,
    root: { id, path: "/data/�" },
    mountPoint: "/data/�",
    device: "disk",
    fileSystem: "ext4",
    readOnly: true,
    capacity: null,
    problem: "Size unavailable",
  }));
  const calls: unknown[] = [];
  mockIPC((command, payload) => {
    if (command === "list_volumes") return disks;
    if (command === "browse_volume" || command === "start_scan") {
      calls.push([command, (payload as Record<string, unknown>).rootId]);
      if (command === "browse_volume") return { id: 4, shortcuts: [] };
      return 1;
    }
    if (command === "browse_page") return { entries: [], total: 0 };
    if (command === "close_listing") {
      calls.push([command, payload]);
      return null;
    }
    throw new Error(command);
  });
  render(<App />);
  await userEvent.click(drives());
  const rows = await screen.findAllByRole("listitem");
  const second = rows[1];
  if (!second) throw new Error("The second drive was not listed");
  expect(second).toHaveTextContent("Size unknown");
  await userEvent.click(within(second).getByRole("button", { name: /Browse/ }));
  await screen.findByText("No visible entries in this folder.");
  await userEvent.click(screen.getByRole("button", { name: "Scan volume" }));
  await screen.findByRole("heading", { name: "Scanning volume…" });
  expect(calls).toEqual([
    ["browse_volume", 87],
    ["close_listing", { listing: 4 }],
    ["start_scan", 87],
  ]);
});

it("offers the folder picker when no drives are mounted", async () => {
  installBackend({ volumes: [] });
  render(<App />);
  await userEvent.click(drives());
  expect(await screen.findByText(/No mounted local volumes/)).toBeVisible();
  expect(screen.getByRole("button", { name: "Scan a folder" })).toBeEnabled();
  expect(screen.queryByRole("button", { name: /Scan volume/ })).not.toBeInTheDocument();
});

it("closes a listing that arrives after leaving the browser", async () => {
  installBackend();
  let finish!: (listing: Listing) => void;
  const opening = new Promise<Listing>((resolve) => {
    finish = resolve;
  });
  using browse = vi.spyOn(volume, "browseVolume").mockReturnValueOnce(opening);
  using close = vi.spyOn(volume, "closeListing");
  render(<App />);
  await userEvent.click(drives());
  await userEvent.click(await screen.findByRole("button", { name: "Browse /data" }));
  expect(browse).toHaveBeenCalledOnce();
  await userEvent.click(drives());
  finish({ id: 9, shortcuts: [] });
  await waitFor(() => {
    expect(close).toHaveBeenCalledWith(9);
  });
});

it("reuses live rows across pages and opens the new folder from a short last page", async () => {
  const files = Array.from({ length: 100 }, (_, i) => file(`file-${String(i)}`, 4096));
  installBackend({
    disk: folder("/data", [
      ...files,
      file("notes", 4096),
      folder("web-app", [file("index.js", 4096)]),
    ]),
  });
  render(<App />);
  await userEvent.click(drives());
  await userEvent.click(await screen.findByRole("button", { name: "Browse /data" }));
  const first = await screen.findByText("file-0");
  await userEvent.click(screen.getByRole("button", { name: "Next" }));
  expect(await screen.findByText("notes")).toBe(first);
  await userEvent.click(screen.getByRole("button", { name: "Previous" }));
  expect(await screen.findByText("file-0")).toBe(first);
  await userEvent.click(screen.getByRole("button", { name: "Next" }));
  await userEvent.click(await screen.findByText("Folder"));
  expect(await screen.findByText("index.js")).toBe(first);
  expect(screen.queryByRole("button", { name: "Previous" })).not.toBeInTheDocument();
});
