import { Channel, invoke } from "@tauri-apps/api/core";
import { mockIPC } from "@tauri-apps/api/mocks";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ScanEvent, Tile } from "@/bindings";
import type { Location } from "@/features/explore/location";
import { installBackend } from "@/test/backend";
import {
  file,
  folder,
  GIB,
  idOf,
  inventedDisk,
  mountPoint,
  scanned,
  unreadableFolder,
  type Draft,
} from "@/test/disk";
import { buildMap } from "./layout";
import { getTreemap } from "./tiles";
import { Treemap } from "./treemap";

const WIDTH = 600;
const HEIGHT = 400;

beforeEach(() => {
  // jsdom has no layout.
  vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(WIDTH);
  vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(HEIGHT);
});
afterEach(() => {
  vi.restoreAllMocks();
});

const disk = () =>
  folder("/data", [
    folder("models", [file("llama.gguf", 5 * GIB), file("qwen.gguf", 3 * GIB)]),
    file("holiday.mkv", 4 * GIB),
    file("notes.iso", 2 * GIB),
    folder("empty"),
    unreadableFolder("private", "Permission denied (os error 13)"),
    folder("devices", [mountPoint("usb", { device: "/dev/sdc1", fileSystem: "exfat" })]),
  ]);

async function scan(source: Draft = disk()): Promise<number> {
  installBackend({ disk: source });
  const onEvent = new Channel<ScanEvent>();
  return new Promise((resolve) => {
    onEvent.onmessage = (event) => {
      if (event.type === "finished") resolve(event.scanId);
    };
    void invoke("start_scan", { rootId: 0, onEvent });
  });
}

interface HostProps {
  scanId: number;
  start?: Location;
  seen?: (location: Location) => void;
  onUp?: () => void;
  since?: number;
}

function Host(props: HostProps) {
  const { scanId, start = { directory: 0, selected: null }, seen, onUp, since = null } = props;
  const [location, setLocation] = useState(start);
  return (
    <Treemap
      since={since}
      momentFor={() => "15 Dec 2026"}
      scanId={scanId}
      location={location}
      name="/data"
      onUp={onUp}
      onNavigate={(next) => {
        seen?.(next);
        setLocation(next);
      }}
    />
  );
}

/** Renders the map and waits for it. `at` is a point in the middle of a named tile. */
async function setUp(props: Omit<HostProps, "scanId" | "seen"> = {}) {
  const scanId = await scan();
  const tiles = await getTreemap(scanId, 0, null);
  const seen = vi.fn<(location: Location) => void>();
  render(<Host scanId={scanId} seen={seen} {...props} />);
  const map = screen.getByRole("listbox", { name: "Map of /data" });
  await waitFor(() => {
    expect(map).toHaveAttribute("aria-busy", "false");
  });

  const { boxes } = buildMap(tiles, WIDTH, HEIGHT);
  const find = (name: string) =>
    tiles.findIndex((tile) => tile.type === "item" && tile.name === name);
  const at = (name: string) => {
    const box = boxes[find(name)];
    if (!box) throw new Error(`no tile ${name}`);
    return { clientX: (box.x0 + box.x1) / 2, clientY: (box.y0 + box.y1) / 2 };
  };
  const id = (name: string) => {
    const tile = tiles[find(name)];
    if (tile?.type !== "item") throw new Error(`no tile ${name}`);
    return tile.id;
  };
  const active = () => {
    const option = map.getAttribute("aria-activedescendant");
    return option ? document.getElementById(option) : null;
  };
  return { map, seen, at, id, active, user: userEvent.setup() };
}

const tooltip = () => screen.queryByTestId("map-tooltip");

describe("Treemap with a pointer", () => {
  it("explains the tile under the pointer, with its path, size and share", async () => {
    const { map, at } = await setUp();
    fireEvent.pointerMove(map, at("llama.gguf"));
    expect(tooltip()).toHaveTextContent("5.0 GiB · 36% of the open folder");
    expect(tooltip()).toHaveTextContent("llama.gguf");
    expect(tooltip()).toHaveTextContent("in models");
    fireEvent.pointerLeave(map);
    expect(tooltip()).not.toBeInTheDocument();
  });

  it("says how many files a folder holds", async () => {
    const { map, at } = await setUp();
    const { clientX } = at("models");
    // Its strip.
    fireEvent.pointerMove(map, { clientX, clientY: 5 });
    expect(tooltip()).toHaveTextContent("Folder, 2 files");
  });

  it("highlights the clicked tile at any depth", async () => {
    const { map, seen, at, id, active } = await setUp();
    fireEvent.click(map, at("llama.gguf"));
    expect(seen).toHaveBeenLastCalledWith({
      directory: 0,
      selected: { id: id("llama.gguf"), child: id("models") },
    });
    expect(active()).toHaveTextContent("llama.gguf, file, 5.0 GiB, 36%");
  });

  it("opens the folder of a tile on double click, a file highlighted in it", async () => {
    const { map, seen, at, id } = await setUp();
    fireEvent.doubleClick(map, at("llama.gguf"));
    expect(seen).toHaveBeenLastCalledWith({
      directory: id("models"),
      selected: { id: id("llama.gguf"), child: id("llama.gguf") },
    });
  });

  it("does nothing on a double click on a file of the open folder", async () => {
    const { map, seen, at } = await setUp();
    fireEvent.doubleClick(map, at("holiday.mkv"));
    expect(seen).not.toHaveBeenCalled();
  });
});

describe("Treemap with a keyboard", () => {
  it("goes to the largest and the smallest item and moves by position", async () => {
    const { map, active, user } = await setUp();
    await user.tab();
    expect(map).toHaveFocus();
    expect(active()).toBeNull();

    await user.keyboard("{ArrowDown}");
    expect(active()).toHaveTextContent("models, folder, 8.0 GiB, 57%");
    const first = active()?.id;
    expect(tooltip()).toHaveTextContent("8.0 GiB");

    await user.keyboard("{ArrowRight}");
    expect(active()).toHaveTextContent("holiday.mkv, file, 4.0 GiB");
    expect(active()?.id).not.toBe(first);
    await user.keyboard("{End}");
    expect(active()).toHaveTextContent("notes.iso, file, 2.0 GiB");
    await user.keyboard("{Home}");
    expect(active()).toHaveTextContent("models");
  });

  it("opens with Enter", async () => {
    const { seen, id, user } = await setUp();
    await user.tab();
    await user.keyboard("{Home}{Enter}");
    expect(seen).toHaveBeenLastCalledWith({ directory: id("models"), selected: null });
  });

  it.each(["{Escape}", "{Backspace}"])("goes up with %s", async (key) => {
    const onUp = vi.fn();
    const { user } = await setUp({ onUp });
    await user.tab();
    await user.keyboard(key);
    expect(onUp).toHaveBeenCalledOnce();
  });

  it("drops the details of the keyboard when the highlight moves elsewhere", async () => {
    const { map, at, user } = await setUp();
    await user.tab();
    await user.keyboard("{Home}");
    expect(tooltip()).toBeInTheDocument();
    // As a click does that no movement of the pointer came before.
    fireEvent.click(map, at("holiday.mkv"));
    expect(tooltip()).not.toBeInTheDocument();
  });

  it("highlights the item that holds a tile which is not on the map", async () => {
    const { active } = await setUp({
      start: { directory: 0, selected: { id: 9999, child: 1 } },
    });
    expect(active()).toHaveTextContent("models");
  });
});

/** A tile list of a folder with one file of this name. */
const oneFile = (name: string): Tile[] => [
  {
    type: "item",
    parent: null,
    allocatedBytes: 8192,
    id: 0,
    name: "/data",
    kind: "directory",
    fileCount: 101,
    complete: true,
    change: null,
  },
  {
    type: "item",
    parent: 0,
    allocatedBytes: 4096,
    id: 1,
    name,
    kind: "file",
    fileCount: 0,
    complete: true,
    change: null,
  },
  { type: "smaller", parent: 0, allocatedBytes: 4096, count: 100 },
];

describe("Treemap states", () => {
  it("lets the keyboard reach and explain the tile for smaller items", async () => {
    mockIPC(() => oneFile("a.bin"));
    const seen = vi.fn();
    render(<Host scanId={1} seen={seen} start={{ directory: 0, selected: { id: 1, child: 1 } }} />);
    const map = await screen.findByRole("listbox");
    await screen.findByRole("option", { name: /a\.bin/ });
    const user = userEvent.setup();
    await user.tab();
    await user.keyboard("{ArrowRight}{ArrowDown}");
    expect(screen.getByRole("option")).toHaveTextContent("100 smaller items, 4.0 KiB, 50%");
    expect(tooltip()).toHaveTextContent("Too small to show one by one");
    expect(seen).toHaveBeenLastCalledWith({ directory: 0, selected: null });
    expect(map).toHaveFocus();
  });

  it.each([
    ["empty", "The folder is empty, or nothing in it was measured."],
    ["devices", "The folder is empty, or nothing in it was measured."],
    ["private", "Not everything in this folder could be read."],
  ])("says why there is nothing to draw in %s", async (name, reason) => {
    const scanId = await scan();
    const directory = idOf(scanned(disk()), `/data/${name}`);
    render(<Host scanId={scanId} start={{ directory, selected: null }} />);
    expect(await screen.findByRole("status")).toHaveTextContent(`Nothing to draw. ${reason}`);
  });

  it("says that the result is gone", async () => {
    await scan();
    render(<Host scanId={99} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("no longer in memory");
    expect(screen.queryByRole("button", { name: "Try again" })).not.toBeInTheDocument();
  });

  it("shows what the system reported and asks again", async () => {
    let calls = 0;
    mockIPC(() => {
      calls += 1;
      if (calls > 1) return oneFile("a.bin");
      // eslint-disable-next-line @typescript-eslint/only-throw-error -- Tauri rejects with an object.
      throw { code: "scan_failed", message: "Input/output error" };
    });
    render(<Host scanId={1} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("Input/output error");
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => {
      expect(screen.getByRole("listbox")).toHaveAttribute("aria-busy", "false");
    });
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("keeps the old map while loading and drops an answer that comes too late", async () => {
    const answers = new Map<unknown, (tiles: Tile[]) => void>();
    mockIPC(
      (_, args) =>
        new Promise((resolve) => {
          answers.set((args as { directory: number }).directory, resolve);
        }),
    );
    const at = (directory: number) => (
      <Treemap
        since={null}
        scanId={1}
        location={{ directory, selected: { id: 1, child: 1 } }}
        name="/data"
        onNavigate={() => undefined}
      />
    );
    const { rerender } = render(at(0));
    answers.get(0)?.(oneFile("first"));
    await screen.findByRole("option", { name: /first/ });

    rerender(at(5));
    expect(screen.getByRole("listbox")).toHaveAttribute("aria-busy", "true");
    // The old map can no longer be used.
    expect(screen.queryByRole("option")).not.toBeInTheDocument();
    rerender(at(6));
    answers.get(6)?.(oneFile("newest"));
    await screen.findByRole("option", { name: /newest/ });
    answers.get(5)?.(oneFile("late"));
    await new Promise((resolve) => setTimeout(resolve));
    expect(screen.getByRole("option")).toHaveTextContent("newest");
  });
});

describe("Treemap while comparing", () => {
  async function compare() {
    installBackend({ disk: inventedDisk(20) });
    const onEvent = new Channel<ScanEvent>();
    const scanId = await new Promise<number>((resolve) => {
      onEvent.onmessage = (event) => {
        if (event.type === "finished") resolve(event.scanId);
      };
      void invoke("start_scan", { rootId: 0, onEvent });
    });
    render(<Host scanId={scanId} since={6} />);
    const map = screen.getByRole("listbox", { name: "Map of /data" });
    await waitFor(() => {
      expect(map).toHaveAttribute("aria-busy", "false");
    });
    return { map, user: userEvent.setup() };
  }

  it("says what the colours mean", async () => {
    await compare();
    const legend = screen.getByRole("list", { name: "Colours of the map" });
    expect(legend).toHaveTextContent("ShrunkSameGrownNew or small beforeNot compared");
    expect(screen.getByText(/^Since 15 Dec 2026\./)).toBeInTheDocument();
  });

  it("speaks and shows the change of the highlighted tile", async () => {
    const { user } = await compare();
    await user.tab();
    await user.keyboard("{Home}");

    expect(screen.getByRole("option")).toHaveTextContent(/ml-lab, folder, .*GiB since 15 Dec 2026/);
    expect(tooltip()).toHaveTextContent(/[+−]\d+\.\d GiB since 15 Dec 2026/);
  });
});
