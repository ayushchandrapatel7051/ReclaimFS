import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { History, SnapshotId } from "@/bindings";
import { getHistory, removeSnapshot } from "@/features/history/history";
import { startScan } from "@/features/scan/scan";
import { installBackend } from "@/test/backend";
import { file, folder, inventedDisk, MIB, unreadableFolder } from "@/test/disk";
import { ExploreView } from "./explore-view";
import { SCANNED_FOLDER, type Location } from "./location";

beforeEach(() => {
  // jsdom has no layout.
  vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(600);
  vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(1200);
});
afterEach(() => {
  vi.restoreAllMocks();
});

async function show({ earlier = 12, disk = inventedDisk(20) } = {}) {
  installBackend({ disk, earlier });
  const scanId = await new Promise<number>((resolve) => {
    void startScan(0, (event) => {
      if (event.type === "finished") resolve(event.scanId);
    });
  });
  const history = await getHistory(scanId);
  function Page({ known }: { known: History | null }) {
    const [location, setLocation] = useState<Location>({
      directory: SCANNED_FOLDER,
      selected: null,
    });
    const [since, setSince] = useState<SnapshotId | null>(null);
    return (
      <ExploreView
        scanId={scanId}
        location={location}
        onNavigate={setLocation}
        history={known}
        since={since}
        onSince={setSince}
        onGone={() => {
          setSince(null);
        }}
      />
    );
  }
  const view = render(<Page known={history} />);
  await screen.findByRole("grid", { name: "Contents of /data" });
  return { ...view, Page, scanId, history, user: userEvent.setup() };
}

const choice = () => screen.getByRole("combobox", { name: "Compare with" });
const header = (name: string) => screen.queryByRole("columnheader", { name });
const row = (name: string) => screen.getByRole("row", { name: new RegExp(name) });
const rows = () => screen.getAllByRole("row").slice(1);
/** Chooses the scan that was so many scans before the present one. */
function compareWith(history: History, back: number) {
  const id = history.snapshots[back]?.id;
  fireEvent.change(choice(), { target: { value: String(id) } });
}
const comparing = () =>
  waitFor(() => {
    expect(header("Change")).toBeInTheDocument();
    expect(screen.getByRole("grid")).toHaveAttribute("aria-busy", "false");
  });

describe("choosing an earlier scan", () => {
  it("offers the earlier scans, newest first, without the present one", async () => {
    const { history } = await show();
    const options = within(choice()).getAllByRole<HTMLOptionElement>("option");
    const ids = history.snapshots.filter(({ id }) => id !== history.current).map(({ id }) => id);

    expect(options[0]).toHaveTextContent("Nothing");
    expect(options.slice(1).map(({ value }) => Number(value))).toEqual(ids);
    expect(options[1]).toHaveTextContent("21 Dec 2026");
  });

  it("is not there without an earlier scan", async () => {
    await show({ earlier: 0 });
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument();
  });

  it("is not there while the history is not known", async () => {
    const { Page, unmount } = await show();
    unmount();
    render(<Page known={null} />);
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument();
  });
});

describe("the list while comparing", () => {
  it("shows the change of each item with a sign, the largest growth first", async () => {
    const { history } = await show();
    compareWith(history, 6);
    await comparing();

    expect(header("Change")).toHaveAttribute("aria-sort", "descending");
    expect(header("Modified")).toBeInTheDocument();
    expect(rows()[0]).toHaveTextContent("holiday.mkv");
    expect(rows()[1]).toHaveTextContent("ml-lab");
    expect(row("ml-lab")).toHaveTextContent(/\+\d+\.\d GiB/);
    expect(row("downloads")).toHaveTextContent(/[+−]\d+\.\d GiB/);
    expect(row("photos")).toHaveTextContent("No change");
    expect(row("holiday")).toHaveTextContent(/New/);
    expect(within(row("holiday")).getByTitle(/^Not there or small on \d+ Dec 2026/)).toBeVisible();
    expect(row("Übersicht")).toHaveTextContent("—too small to be recorded");
    expect(row("usb-drive")).not.toHaveTextContent("—");
  });

  it("says about where something could not be read", async () => {
    const work = folder("work", [
      file("a.bin", 20 * MIB),
      unreadableFolder("locked", "Permission denied"),
    ]);
    const { history } = await show({ disk: folder("/data", [work]) });
    compareWith(history, 6);
    await comparing();

    expect(row("work")).toHaveTextContent("≈ about No change");
    expect(row("work")).toHaveTextContent("something could not be read");
  });

  it("goes back to the order from before when comparing ends", async () => {
    const { history, user } = await show();
    await user.click(screen.getByRole("button", { name: "Name" }));
    compareWith(history, 6);
    await comparing();
    expect(header("Name")).toHaveAttribute("aria-sort", "none");

    await user.selectOptions(choice(), "Nothing");
    await waitFor(() => {
      expect(header("Change")).not.toBeInTheDocument();
    });
    expect(header("Name")).toHaveAttribute("aria-sort", "ascending");
    expect(header("Changed")).toBeInTheDocument();
  });

  it("keeps the order when another scan is chosen", async () => {
    const { history, user } = await show();
    compareWith(history, 1);
    await comparing();
    await user.click(screen.getByRole("button", { name: "Name" }));

    compareWith(history, 6);
    await comparing();
    expect(header("Name")).toHaveAttribute("aria-sort", "ascending");
  });

  it("keeps the old list until the answer is there", async () => {
    const { history } = await show();
    const before = rows().map((one) => one.textContent);
    compareWith(history, 6);

    expect(rows().map((one) => one.textContent)).toEqual(before);
    expect(header("Change")).not.toBeInTheDocument();
    await comparing();
  });

  it("says that the chosen scan was removed, and offers to stop", async () => {
    const { history, scanId, user } = await show();
    const removed = history.snapshots[6]?.id ?? 0;
    await removeSnapshot(scanId, removed);
    compareWith(history, 6);

    expect(await screen.findByRole("alert")).toHaveTextContent("This earlier scan was removed");
    expect(screen.getByRole("grid")).toHaveAttribute("aria-busy", "false");
    expect(rows().length).toBeGreaterThan(5);

    await user.click(screen.getByRole("button", { name: "Stop comparing" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(choice()).toHaveValue("");
  });
});
