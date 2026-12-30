import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "@/app";
import type { Volume } from "@/bindings";

const GIB = 1024 ** 3;
const FAILURE = "could not read /proc/self/mountinfo: Permission denied (os error 13)";

const system: Volume = {
  mountPoint: "/",
  device: "/dev/sda1",
  fileSystem: "ext4",
  readOnly: false,
  capacity: {
    totalBytes: 100 * GIB,
    usedBytes: 80 * GIB,
    availableBytes: 15 * GIB,
    reservedBytes: 5 * GIB,
  },
  problem: null,
};
const data: Volume = {
  mountPoint: "/data",
  device: "/dev/sdb1",
  fileSystem: "xfs",
  readOnly: true,
  capacity: {
    totalBytes: 500 * GIB,
    usedBytes: 475 * GIB,
    availableBytes: 25 * GIB,
    reservedBytes: 0,
  },
  problem: null,
};

/** Answers `list_volumes` with one reply per call, in order. */
function mockVolumes(...replies: (() => Promise<Volume[]>)[]) {
  const listVolumes = vi.fn<() => Promise<Volume[]>>();
  for (const reply of replies) listVolumes.mockImplementationOnce(reply);
  mockIPC((command) => {
    if (command !== "list_volumes") throw new Error(`unexpected command ${command}`);
    return listVolumes().then((list) =>
      list.map((volume, index) => ({
        ...volume,
        mountId: index + 1,
        root: { id: index, path: volume.mountPoint },
      })),
    );
  });
  return listVolumes;
}

const volumes =
  (...list: Volume[]) =>
  () =>
    Promise.resolve(list);
const rejection = { code: "volumes_unreadable", message: FAILURE };
// eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors -- Tauri rejects with a plain object
const failure = () => Promise.reject(rejection);
const never = () => new Promise<Volume[]>(() => undefined);

const title = () => screen.getByRole("heading", { level: 2, name: /volume/i });
const refreshButton = () => screen.getByRole("button", { name: "Refresh" });

describe("volumes view", () => {
  it("says that it is reading until the first answer arrives", () => {
    mockVolumes(never);
    render(<App />);
    expect(title()).toHaveTextContent("Reading volumes…");
    expect(screen.queryByRole("list")).not.toBeInTheDocument();
  });

  it("shows every volume with its figures", async () => {
    mockVolumes(volumes(system, data));
    render(<App />);

    expect(await screen.findByText("2 volumes")).toBe(title());
    expect(screen.getByRole("status")).toHaveTextContent(/^Read at /);

    const [first, second] = screen.getAllByRole("listitem");
    expect(first).toHaveTextContent("/dev/sda1, ext4");
    expect(first).toHaveTextContent("15.0 GiB available");
    expect(first).toHaveTextContent("80.0 GiB used of 100.0 GiB");
    expect(first).toHaveTextContent("5.0 GiB reserved");
    expect(second).toHaveTextContent("/dev/sdb1, xfs, read-only");
    expect(second).not.toHaveTextContent("reserved");
  });

  it("draws one segment per part, in proportion, with reserved space last", async () => {
    mockVolumes(volumes(system, data));
    render(<App />);
    const segments = (meter: HTMLElement) =>
      [...meter.querySelectorAll<HTMLElement>("[data-part]")].map((segment) => [
        segment.dataset.part,
        Number(segment.style.flexGrow),
      ]);

    expect(segments(await screen.findByRole("meter", { name: "Capacity of /" }))).toEqual([
      ["used", 80],
      ["available", 15],
      ["reserved", 5],
    ]);
    expect(segments(screen.getByRole("meter", { name: "Capacity of /data" }))).toEqual([
      ["used", 95],
      ["available", 5],
    ]);
  });

  it("gives the meter's figures to screen readers and on keyboard focus", async () => {
    mockVolumes(volumes(system));
    render(<App />);
    const meter = await screen.findByRole("meter", { name: "Capacity of /" });
    expect(meter).toHaveAttribute("aria-valuenow", "80");
    expect(meter).toHaveAttribute(
      "aria-valuetext",
      "80.0 GiB used (80%), 15.0 GiB available (15%), 5.0 GiB reserved (5%)",
    );

    const user = userEvent.setup();
    await user.tab();
    expect(screen.getByRole("button", { name: "Home" })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole("button", { name: "Disks & drives" })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole("button", { name: "Cleanups" })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole("button", { name: "Settings" })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole("radio", { name: "Light" })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole("button", { name: "Scan a folder" })).toHaveFocus();
    await user.tab();
    expect(refreshButton()).toHaveFocus();
    await user.tab();
    expect(meter).toHaveFocus();
    const tooltip = await screen.findByRole("tooltip");
    expect(within(tooltip).getAllByRole("listitem")).toHaveLength(3);
    // The value text already contains these figures, so they are not read out a second time.
    expect(meter).not.toHaveAttribute("aria-describedby");
  });

  it("shows a full volume as full", async () => {
    const full = { totalBytes: 100 * GIB, usedBytes: 95 * GIB, availableBytes: 0 };
    mockVolumes(volumes({ ...system, capacity: { ...full, reservedBytes: 5 * GIB } }));
    render(<App />);
    expect(await screen.findByRole("listitem")).toHaveTextContent("0 B available");
  });

  it("explains an empty list", async () => {
    mockVolumes(volumes());
    render(<App />);
    expect(await screen.findByText("No volumes found")).toBe(title());
    expect(screen.getByText(/Mount one, then refresh/)).toBeInTheDocument();
  });

  it("shows why reading failed and recovers on refresh", async () => {
    mockVolumes(failure, volumes(data));
    render(<App />);
    expect(await screen.findByRole("alert")).toHaveTextContent(FAILURE);
    expect(title()).toHaveTextContent("Volumes could not be read");

    await userEvent.click(refreshButton());
    expect(await screen.findByText("1 volume")).toBe(title());
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("shows that a retry is running and announces a second failure", async () => {
    let fail: (reason: object) => void = () => undefined;
    const pending = () =>
      new Promise<Volume[]>((_, reject) => {
        fail = reject;
      });
    mockVolumes(failure, pending);
    render(<App />);
    await screen.findByRole("alert");

    await userEvent.click(refreshButton());
    expect(screen.getByRole("status")).toHaveTextContent("Reading volumes…");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    fail(rejection);
    expect(await screen.findByRole("alert")).toHaveTextContent(FAILURE);
    expect(screen.getByRole("status")).toBeEmptyDOMElement();
  });

  it("keeps the figures while a refresh runs, and runs one at a time", async () => {
    let answer: (volumes: Volume[]) => void = () => undefined;
    const pending = () => new Promise<Volume[]>((resolve) => (answer = resolve));
    const listVolumes = mockVolumes(volumes(system), pending);
    render(<App />);
    await screen.findByText("1 volume");

    await userEvent.click(refreshButton());
    await userEvent.click(refreshButton());
    expect(listVolumes).toHaveBeenCalledTimes(2);
    expect(refreshButton()).toHaveFocus();
    expect(screen.getByRole("status")).toHaveTextContent("Reading volumes…");
    expect(screen.getByRole("listitem")).toHaveTextContent("15.0 GiB available");

    answer([data]);
    expect(await screen.findByText("/dev/sdb1, xfs, read-only")).toBeInTheDocument();
  });

  it("keeps the last figures, marked as old, when a refresh fails", async () => {
    mockVolumes(volumes(system), failure);
    render(<App />);
    await screen.findByText("1 volume");

    await userEvent.click(refreshButton());
    expect(await screen.findByRole("alert")).toHaveTextContent("Refresh failed");
    expect(screen.getByRole("alert")).toHaveTextContent(FAILURE);
    expect(screen.getByRole("listitem")).toHaveTextContent("15.0 GiB available");
  });
});
