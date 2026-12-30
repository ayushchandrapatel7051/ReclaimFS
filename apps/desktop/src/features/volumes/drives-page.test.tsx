import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it } from "vitest";
import { App } from "@/app";
import type { Drive } from "@/bindings";
import { installBackend } from "@/test/backend";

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
