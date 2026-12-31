import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { TreemapProps } from "@/features/treemap/treemap";
import { startScan } from "@/features/scan/scan";
import { installBackend } from "@/test/backend";
import { file, folder, idOf, mountPoint, scanned, unreadableFolder, type Draft } from "@/test/disk";
import { findChild, getChildren } from "./directory";
import { ExploreView } from "./explore-view";
import { SCANNED_FOLDER, type Location } from "./location";
import { ROW_HEIGHT } from "./virtual";

vi.mock("./directory", async (importOriginal) => {
  const original = await importOriginal<{
    findChild: typeof findChild;
    getChildren: typeof getChildren;
  }>();
  return { findChild: vi.fn(original.findChild), getChildren: vi.fn(original.getChildren) };
});

/** What the view last gave the map. */
let map: TreemapProps;
vi.mock("@/features/treemap/treemap", () => ({
  Treemap: (props: TreemapProps) => {
    map = props;
    return <p>Map of {props.name}</p>;
  },
}));

/** Ten rows and the header. */
const HEIGHT = 11 * ROW_HEIGHT;

beforeEach(() => {
  Object.defineProperty(HTMLElement.prototype, "clientHeight", {
    configurable: true,
    get: () => HEIGHT,
  });
});

afterEach(() => {
  Reflect.deleteProperty(HTMLElement.prototype, "clientHeight");
  vi.mocked(getChildren).mockClear();
  vi.mocked(findChild).mockClear();
});

const small = () =>
  folder("/data", [
    folder("photos", [file("a.jpg", 8192), file("b.jpg", 4096)], { modified: 1_000_000 }),
    file("Video.mkv", 1_048_576, { modified: 3_000_000 }),
    file("archive.tar", 65_536, { hardLinked: true, modified: 2_000_000 }),
    file("copy.tar", 0, { hardLinked: true, countedElsewhere: true }),
    mountPoint("usb-drive", { device: "/dev/sdc1", fileSystem: "exfat" }),
    folder("empty"),
  ]);

/** A folder of files `f00000`, `f00001` and so on, each smaller than the one before. */
const full = (count: number) =>
  folder("/data", [
    folder(
      "cache",
      Array.from({ length: count }, (_, index) =>
        file(`f${String(index).padStart(5, "0")}`, (count - index) * 4096),
      ),
    ),
  ]);

/** Renders the view of a finished scan, the way the result page does. */
async function show(disk: Draft = small(), path = "/data", selected?: string) {
  installBackend({ disk });
  const entries = scanned(disk);
  const id = (at: string) => idOf(entries, at);
  const scanId = await new Promise<number>((resolve) => {
    void startScan(0, (event) => {
      if (event.type === "finished") resolve(event.scanId);
    });
  });

  const at = (directory: string, child?: string): Location => ({
    directory: id(directory),
    selected: child === undefined ? null : { id: id(child), child: id(child) },
  });
  const initial = at(path, selected);
  let navigate: (location: Location) => void = () => undefined;
  const visited: Location[] = [];
  function Page() {
    const [location, setLocation] = useState(initial);
    navigate = setLocation;
    return (
      <ExploreView
        history={null}
        since={null}
        onSince={vi.fn()}
        onGone={vi.fn()}
        scanId={scanId}
        location={location}
        onNavigate={(next) => {
          visited.push(next);
          setLocation(next);
        }}
      />
    );
  }
  const view = render(<Page />);
  return {
    ...view,
    user: userEvent.setup(),
    scanId,
    at,
    visited,
    /** A change from outside, such as from the map. */
    goTo: (next: Location) => {
      act(() => {
        navigate(next);
      });
    },
  };
}

const bySize = { key: "size", descending: true } as const;
const grid = (name = "/data") => screen.findByRole("grid", { name: `Contents of ${name}` });
/** The rows below the header. */
const rows = () => screen.getAllByRole("row").slice(1);
const names = () => rows().map((row) => within(row).getAllByRole("gridcell")[0]?.textContent);
const row = (name: string) => screen.getByRole("row", { name: new RegExp(name) });
const findRow = (name: string) => screen.findByRole("row", { name: new RegExp(name) });
const highlighted = () => screen.queryAllByRole("row", { selected: true });
const scrollTo = (top: number) => {
  const element = screen.getByRole("grid");
  element.scrollTop = top;
  fireEvent.scroll(element);
};

describe("the list", () => {
  it("shows the folder by size with what is known about each item", async () => {
    await show();
    await grid();

    expect(names()).toEqual([
      "File: Video.mkv",
      "File: archive.tarhard link",
      "Folder: photos",
      "Folder: empty",
      "File: copy.tar",
      "Folder: usb-drive",
    ]);
    expect(screen.getByRole("grid")).toHaveAttribute("aria-rowcount", "7");
    expect(row("Video")).toHaveAttribute("aria-rowindex", "2");
    expect(row("Video")).toHaveTextContent("1.0 MiB92%");
    expect(row("photos")).toHaveTextContent("16.0 KiB1%2");
    expect(row("Video")).toHaveTextContent("4 Feb 1970");
  });

  it("says why an item has no size, and never 0 B", async () => {
    await show();
    await grid();

    expect(row("usb-drive")).toHaveTextContent("Another volume: /dev/sdc1, exfat");
    expect(row("copy")).toHaveTextContent("Counted at another name");
    expect(screen.getByRole("grid")).not.toHaveTextContent(/\b0 B/);
    expect(screen.queryByRole("button", { name: "Open usb-drive" })).not.toBeInTheDocument();
  });

  it("marks a size that is a lower limit, and says so for the folder", async () => {
    await show(folder("/data", [unreadableFolder("private", "Permission denied")]));
    await grid();

    expect(row("private")).toHaveTextContent("≥ at least 4.0 KiB");
    expect(screen.getByText(/sizes are lower limits/)).toBeInTheDocument();
  });

  it("draws only the rows in view and reads their pages as they are reached", async () => {
    await show(full(2000), "/data/cache");
    await grid("cache");

    expect(rows()).toHaveLength(18);
    expect(getChildren).toHaveBeenCalledTimes(1);

    scrollTo(1000 * ROW_HEIGHT);
    expect(await findRow("f01000")).toHaveAttribute("aria-rowindex", "1002");
    // The rows in view, and the tab stop at the top.
    expect(rows().length).toBeLessThanOrEqual(28);
    const offsets = vi.mocked(getChildren).mock.calls.map((call) => call[4]);
    expect(offsets).toEqual([0, 800, 1000]);
  });

  it("does not ask for every page that fast scrolling passes", async () => {
    await show(full(20_000), "/data/cache");
    await grid("cache");

    for (let at = 500; at <= 15_000; at += 500) scrollTo(at * ROW_HEIGHT);
    // A row that is not read yet holds its place.
    expect(rows()[1]).toHaveTextContent("Loading");
    await findRow("f15000");
    expect(vi.mocked(getChildren).mock.calls.length).toBeLessThanOrEqual(6);
  });

  it("releases old pages while keeping the keyboard selection and reloads a page on return", async () => {
    const { user } = await show(full(4000), "/data/cache");
    await grid("cache");
    await user.click(row("f00001"));
    for (let index = 300; index < 4000; index += 400) {
      scrollTo(index * ROW_HEIGHT);
      await screen.findByText(`f${String(index).padStart(5, "0")}`);
    }
    expect(row("f00001")).toHaveFocus();
    expect(row("f00001")).toHaveAttribute("aria-selected", "true");
    vi.mocked(getChildren).mockClear();
    scrollTo(300 * ROW_HEIGHT);
    await screen.findByText("f00300");
    expect(vi.mocked(getChildren).mock.calls.map((call) => call[4])).toEqual([200]);
    await user.keyboard("{ArrowDown}");
    expect(row("f00002")).toHaveFocus();
  });
});

describe("sorting", () => {
  const header = (name: string) => screen.getByRole("columnheader", { name });
  const sortBy = (name: string) => screen.getByRole("button", { name });

  it("starts with the largest, and a second click turns the order around", async () => {
    const { user } = await show();
    await grid();
    expect(header("Size")).toHaveAttribute("aria-sort", "descending");

    await user.click(sortBy("Size"));
    await waitFor(() => {
      expect(header("Size")).toHaveAttribute("aria-sort", "ascending");
    });
    await waitFor(() => {
      expect(names()[0]).toBe("File: copy.tar");
    });
    // What was not measured stays last.
    expect(names().at(-1)).toBe("Folder: usb-drive");
  });

  it("starts names with A, and dates with the newest", async () => {
    const { user } = await show();
    await grid();

    await user.click(sortBy("Name"));
    await waitFor(() => {
      expect(names()[0]).toContain("archive.tar");
    });
    expect(header("Name")).toHaveAttribute("aria-sort", "ascending");
    expect(header("Size")).toHaveAttribute("aria-sort", "none");

    await user.click(sortBy("Changed"));
    await waitFor(() => {
      expect(header("Changed")).toHaveAttribute("aria-sort", "descending");
    });
    await user.click(sortBy("Files"));
    await waitFor(() => {
      expect(names()[0]).toBe("Folder: photos");
    });
  });

  it("keeps the highlighted item and goes to the top, not to the item", async () => {
    const { user, visited } = await show(full(1000), "/data/cache", "/data/cache/f00500");
    await findRow("f00500");
    expect(screen.getByRole("grid").scrollTop).toBeGreaterThan(0);

    vi.mocked(getChildren).mockClear();
    vi.mocked(findChild).mockClear();
    await user.click(sortBy("Name"));
    await waitFor(() => {
      expect(screen.getByRole("grid")).toHaveAttribute("aria-busy", "false");
    });
    // The item is not looked for in the new order.
    expect(findChild).not.toHaveBeenCalled();
    expect(vi.mocked(getChildren).mock.calls.map((call) => call[4])).toEqual([0]);
    expect(screen.getByRole("grid").scrollTop).toBe(0);
    expect(names()[0]).toBe("File: f00000");
    expect(visited).toEqual([]);

    scrollTo(500 * ROW_HEIGHT);
    expect(await findRow("f00500")).toHaveAttribute("aria-selected", "true");
  });
});

describe("opening folders", () => {
  it("highlights with a click and opens with a double click", async () => {
    const { user, at, visited } = await show();
    await grid();

    await user.click(row("photos"));
    expect(visited).toEqual([at("/data", "/data/photos")]);
    expect(highlighted()).toEqual([row("photos")]);

    await user.dblClick(row("photos"));
    await grid("photos");
    expect(visited.at(-1)).toEqual(at("/data/photos"));
  });

  it("has a button on every folder", async () => {
    const { user, at, visited } = await show();
    await grid();

    await user.click(screen.getByRole("button", { name: "Open photos" }));
    await grid("photos");
    // Only the folder is opened, the button does not also highlight its row.
    expect(visited).toEqual([at("/data/photos")]);
    expect(rows()[0]).toHaveFocus();
  });

  it("opens with Enter, goes back with Backspace and keeps the focus in the list", async () => {
    const { user, at, visited } = await show();
    await grid();

    await user.click(row("photos"));
    await user.keyboard("{Enter}");
    await grid("photos");
    await waitFor(() => {
      expect(rows()[0]).toHaveFocus();
    });
    expect(screen.getByRole("status")).toHaveTextContent("Opened photos, 2 items");

    await user.keyboard("{Backspace}");
    await grid();
    expect(visited.at(-1)).toEqual(at("/data", "/data/photos"));
    await waitFor(() => {
      expect(row("photos")).toHaveFocus();
    });
    expect(highlighted()).toEqual([row("photos")]);
  });

  it("keeps the focus when the folder is empty, and can leave it again", async () => {
    const { user } = await show();
    await grid();

    await user.click(screen.getByRole("button", { name: "Open empty" }));
    expect(await grid("empty")).toHaveFocus();
    expect(screen.getByText("This folder is empty.")).toBeInTheDocument();

    await user.keyboard("{Backspace}");
    await grid();
    await waitFor(() => {
      expect(row("empty")).toHaveFocus();
    });
  });

  it("keeps the announcement while the folder is sorted", async () => {
    const { user } = await show();
    await grid();
    await user.click(screen.getByRole("button", { name: "Open photos" }));
    await grid("photos");

    vi.mocked(getChildren).mockReturnValueOnce(new Promise(() => undefined));
    await user.click(screen.getByRole("button", { name: "Name" }));
    // Text that goes and comes back would be read again.
    expect(screen.getByRole("status")).toHaveTextContent("Opened photos, 2 items");
  });

  it("does not announce the folder it starts with", async () => {
    await show();
    await grid();
    expect(screen.getByRole("status")).toBeEmptyDOMElement();
  });
});

describe("the path bar", () => {
  it("leads to the folders above and highlights the way back", async () => {
    const { user, at, visited } = await show(small(), "/data/photos");
    await grid("photos");
    const bar = screen.getByRole("navigation", { name: "Folder path" });
    expect(within(bar).getByText("photos").closest("[aria-current]")).toHaveAttribute(
      "aria-current",
      "location",
    );
    expect(within(bar).getAllByRole("button")).toHaveLength(1);

    // The page shows the whole path of the scanned folder elsewhere.
    await user.click(within(bar).getByRole("button", { name: "data" }));
    await grid();
    expect(visited).toEqual([at("/data", "/data/photos")]);
  });
});

describe("the keyboard", () => {
  it("moves the highlight and keeps it in view", async () => {
    const { user } = await show(full(100), "/data/cache");
    await grid("cache");
    await user.click(row("f00000"));
    const list = screen.getByRole("grid");
    const expectAt = (name: string) => {
      expect(row(name)).toHaveFocus();
      expect(highlighted()).toEqual([row(name)]);
    };

    await user.keyboard("{ArrowDown}");
    expectAt("f00001");
    await user.keyboard("{PageDown}");
    expectAt("f00010");
    expect(list.scrollTop).toBe(ROW_HEIGHT);
    await user.keyboard("{End}");
    expectAt("f00099");
    expect(list.scrollTop).toBe(90 * ROW_HEIGHT);
    await user.keyboard("{PageUp}");
    expectAt("f00090");
    await user.keyboard("{ArrowUp}");
    expectAt("f00089");
    await user.keyboard("{Home}");
    expectAt("f00000");
    expect(list.scrollTop).toBe(0);
  });

  it("highlights a row that was not read yet as soon as it is", async () => {
    const { user, at, visited } = await show(full(2000), "/data/cache");
    await grid("cache");
    await user.click(row("f00000"));

    await user.keyboard("{End}");
    await waitFor(() => {
      expect(highlighted()).toEqual([row("f01999")]);
    });
    expect(row("f01999")).toHaveFocus();
    expect(visited.at(-1)).toEqual(at("/data/cache", "/data/cache/f01999"));
  });

  it("has one tab stop, which stays in the document when it is scrolled away", async () => {
    const { user } = await show(full(100), "/data/cache");
    await grid("cache");
    await user.click(row("f00002"));

    scrollTo(60 * ROW_HEIGHT);
    expect(row("f00002")).toHaveFocus();
    expect(rows().filter((element) => element.tabIndex === 0)).toEqual([row("f00002")]);

    await user.keyboard("{ArrowDown}");
    expect(row("f00003")).toHaveFocus();
    expect(screen.getByRole("grid").scrollTop).toBe(3 * ROW_HEIGHT);
  });

  it("leaves Enter to the header buttons", async () => {
    const { user, visited } = await show();
    await grid();

    screen.getByRole("button", { name: "Name" }).focus();
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(screen.getByRole("columnheader", { name: "Name" })).toHaveAttribute(
        "aria-sort",
        "ascending",
      );
    });
    expect(screen.getByRole("button", { name: "Name" })).toHaveFocus();
    expect(visited).toEqual([]);
  });
});

describe("a highlight from outside", () => {
  it("is scrolled to, also far down, without taking the focus", async () => {
    const { at, goTo } = await show(full(3000), "/data/cache");
    await grid("cache");

    goTo(at("/data/cache", "/data/cache/f02500"));
    expect(await findRow("f02500")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("grid").scrollTop).toBe(2491 * ROW_HEIGHT);
    expect(document.body).toHaveFocus();
  });

  it("is followed into another folder", async () => {
    const { at, goTo } = await show(full(300), "/data");
    await grid();

    goTo(at("/data/cache", "/data/cache/f00250"));
    await grid("cache");
    expect(await findRow("f00250")).toHaveAttribute("aria-selected", "true");
  });

  it("is found in a long folder without reading the rows before it", async () => {
    const { at, goTo } = await show(full(7000), "/data/cache");
    await grid("cache");

    goTo(at("/data/cache", "/data/cache/f06500"));
    expect(await findRow("f06500")).toHaveAttribute("aria-selected", "true");
    const offsets = vi.mocked(getChildren).mock.calls.map((call) => call[4]);
    expect(offsets).toEqual([0, 6400]);
  });

  it("is looked for only once, also if it is not in the folder", async () => {
    vi.mocked(findChild).mockResolvedValueOnce(null);
    const { at, goTo } = await show(full(1000), "/data/cache");
    await grid("cache");

    goTo(at("/data/cache", "/data/cache/f00900"));
    scrollTo(500 * ROW_HEIGHT);
    await findRow("f00500");
    expect(findChild).toHaveBeenCalledTimes(1);
    expect(highlighted()).toEqual([]);
  });

  it("is looked for again after a failure", async () => {
    vi.mocked(findChild).mockRejectedValueOnce({ code: "scan_failed", message: "out of memory" });
    const { user } = await show(full(1000), "/data/cache", "/data/cache/f00900");

    expect(await screen.findByRole("alert")).toHaveTextContent("out of memory");
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(await findRow("f00900")).toHaveAttribute("aria-selected", "true");
  });

  it("does not pull the list back after the user scrolled on", async () => {
    await show(full(1000), "/data/cache", "/data/cache/f00100");
    await findRow("f00100");

    scrollTo(700 * ROW_HEIGHT);
    await findRow("f00700");
    expect(screen.getByRole("grid").scrollTop).toBe(700 * ROW_HEIGHT);
  });
});

describe("states", () => {
  it("says that it reads the folder", async () => {
    vi.mocked(getChildren).mockReturnValueOnce(new Promise(() => undefined));
    await show();
    expect(screen.getByText("Reading the folder…")).toBeInTheDocument();
  });

  it("keeps the old folder, dimmed, while the next one loads", async () => {
    const { user } = await show();
    await grid();

    vi.mocked(getChildren).mockReturnValueOnce(new Promise(() => undefined));
    await user.click(screen.getByRole("button", { name: "Open photos" }));
    expect(screen.getByRole("grid", { name: "Contents of /data" })).toHaveAttribute(
      "aria-busy",
      "true",
    );
    expect(row("Video")).toBeInTheDocument();
  });

  it("drops an answer for a folder that was left again", async () => {
    const { at, goTo, scanId } = await show();
    await grid();

    const late = await getChildren(scanId, at("/data/photos").directory, bySize, null, 0, 200);
    let answer: () => void = () => undefined;
    vi.mocked(getChildren).mockReturnValueOnce(
      new Promise((resolve) => {
        answer = () => {
          resolve(late);
        };
      }),
    );
    goTo(at("/data/photos"));
    goTo(at("/data/empty"));
    await grid("empty");
    await act(async () => {
      answer();
      await Promise.resolve();
    });
    expect(screen.getByRole("grid")).toHaveAccessibleName("Contents of empty");
  });

  it("reports what the system said and tries again", async () => {
    vi.mocked(getChildren).mockRejectedValueOnce({ code: "scan_failed", message: "out of memory" });
    const { user } = await show();

    expect(await screen.findByRole("alert")).toHaveTextContent("out of memory");
    await user.click(screen.getByRole("button", { name: "Try again" }));
    await grid();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("keeps the rows when a later page fails", async () => {
    const { user } = await show(full(1000), "/data/cache");
    await grid("cache");

    vi.mocked(getChildren).mockRejectedValueOnce({ code: "scan_failed", message: "out of memory" });
    scrollTo(600 * ROW_HEIGHT);
    expect(await screen.findByRole("alert")).toHaveTextContent("out of memory");
    expect(screen.getByRole("grid")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(await findRow("f00600")).toBeInTheDocument();
  });

  it("says that the result is gone", async () => {
    vi.mocked(getChildren).mockRejectedValueOnce({ code: "unknown_scan", message: "gone" });
    await show();

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "This result is no longer in memory. Use Scan again",
    );
    expect(screen.queryByRole("button", { name: "Try again" })).not.toBeInTheDocument();
  });
});

describe("the map", () => {
  it("gets the open folder, and a way up except from the scanned folder", async () => {
    const { at, goTo, visited } = await show();
    await grid();
    expect(screen.getByText("Map of /data")).toBeInTheDocument();
    expect(map.location.directory).toBe(SCANNED_FOLDER);
    expect(map.onUp).toBeUndefined();

    goTo(at("/data/photos"));
    await grid("photos");
    expect(map.name).toBe("photos");
    act(() => {
      map.onUp?.();
    });
    expect(visited).toEqual([at("/data", "/data/photos")]);
  });

  it("can be chosen instead of the list, for as long as the result is open", async () => {
    const { user, unmount, scanId } = await show();
    await grid();
    const choice = () => within(screen.getByRole("group", { name: "View" }));
    expect(choice().getByRole("radio", { name: "Split" })).toBeChecked();

    await user.click(choice().getByRole("radio", { name: "Map" }));
    unmount();
    const again = (id: number) => (
      <ExploreView
        scanId={id}
        location={{ directory: 0, selected: null }}
        onNavigate={vi.fn()}
        history={null}
        since={null}
        onSince={vi.fn()}
        onGone={vi.fn()}
      />
    );
    const view = render(again(scanId));
    expect(choice().getByRole("radio", { name: "Map" })).toBeChecked();

    view.unmount();
    render(again(scanId + 1));
    expect(choice().getByRole("radio", { name: "Split" })).toBeChecked();
  });
});
