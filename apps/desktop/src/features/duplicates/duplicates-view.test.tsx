import { mockIPC } from "@tauri-apps/api/mocks";
import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { StrictMode } from "react";
import { describe, expect, it, vi } from "vitest";
import type {
  DuplicateEvent,
  DuplicateFile,
  DuplicateGroup,
  DuplicateReport,
  Reclaimable,
} from "@/bindings";
import { SelectionProvider } from "@/features/cleanup/selection";
import type { Location } from "@/features/explore/location";
import { DuplicatesView } from "./duplicates-view";

const MIB = 1024 ** 2;
const GIB = 1024 * MIB;

function copy(id: number, path: string, over: Partial<DuplicateFile> = {}): DuplicateFile {
  return {
    id,
    directory: id + 1000,
    path,
    allocatedBytes: GIB,
    modified: Date.UTC(2026, 11, 22, 12) / 1000,
    otherNames: [],
    otherNameCount: 0,
    outsideNameCount: 0,
    sharesSpace: false,
    protected: null,
    ...over,
  };
}

const exact = (bytes: number): Reclaimable => ({ type: "exact", bytes });

/** `count` copies of a file of 1 GiB. */
function group(first: number, count = 2, over: Partial<DuplicateGroup> = {}): DuplicateGroup {
  return {
    apparentBytes: GIB,
    reclaimable: exact((count - 1) * GIB),
    fileCount: count,
    files: Array.from({ length: count }, (_, index) =>
      copy(first + index, `/data/copy-${String(first + index)}/model.bin`),
    ),
    ...over,
  };
}

function report(groups: DuplicateGroup[], over: Partial<DuplicateReport> = {}): DuplicateReport {
  return {
    minBytes: MIB,
    groupCount: groups.length,
    fileCount: groups.reduce((sum, { fileCount }) => sum + fileCount, 0),
    reclaimable: exact(GIB),
    groups,
    leftOutBytes: 0,
    unreadableCount: 0,
    changedCount: 0,
    readBytes: 0,
    elapsedMs: 100,
    storeProblem: null,
    ...over,
  };
}

interface Search {
  minBytes: number;
  send: (event: DuplicateEvent) => Promise<void>;
}

/** A backend whose searches end when the test says so. `result` is what the groups are read from. */
function backend(result: DuplicateReport | null = null) {
  const state = { result, listError: null as object | null, startError: null as object | null };
  const searches: Search[] = [];
  const asked: { offset: number; limit: number }[] = [];
  const cancel = vi.fn<() => void>();
  mockIPC((command, payload) => {
    const args = payload as Record<string, unknown>;
    switch (command) {
      case "find_duplicates": {
        const channel = args.onEvent as { onmessage: (event: DuplicateEvent) => void };
        searches.push({
          minBytes: args.minBytes as number,
          send: (event) =>
            act(async () => {
              channel.onmessage(event);
              await new Promise((resolve) => setTimeout(resolve));
            }),
        });
        // Tauri rejects with the value itself, not with an `Error`.
        return state.startError ? Promise.reject(state.startError as Error) : null;
      }
      case "cancel_duplicates":
        cancel();
        return null;
      case "list_duplicate_groups": {
        const { offset, limit } = args as { offset: number; limit: number };
        asked.push({ offset, limit });
        if (state.listError) return Promise.reject(state.listError as Error);
        const all = state.result;
        return all && { ...all, groups: all.groups.slice(offset, offset + limit) };
      }
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });
  async function finish(index: number, next: DuplicateReport) {
    state.result = next;
    await searches[index]?.send({ type: "finished" });
  }
  return { state, searches, asked, cancel, finish };
}

function show({ active = true, complete = true, strict = false } = {}) {
  const onShow = vi.fn<(location: Location) => void>();
  const view = (isActive: boolean) => {
    const element = (
      <SelectionProvider>
        <DuplicatesView scanId={1} active={isActive} complete={complete} onShow={onShow} />
      </SelectionProvider>
    );
    return strict ? <StrictMode>{element}</StrictMode> : element;
  };
  const { rerender, unmount } = render(view(active));
  return {
    onShow,
    unmount,
    setActive: (next: boolean) => {
      rerender(view(next));
    },
  };
}

const button = (name: string) => screen.getByRole("button", { name });
const press = (name: string) => userEvent.click(button(name));
const lookFor = () => screen.findByRole("button", { name: "Look for duplicates" });
const status = () => screen.getByRole("status");
const groups = () => screen.getByRole("list", { name: "Groups of files with the same content" });
const bar = () => screen.getByRole("progressbar", { name: "Search progress" });

const progress = (step: "comparing" | "reading", done: number): DuplicateEvent => ({
  type: "progress",
  step,
  doneFiles: done,
  totalFiles: 8,
  doneBytes: done * GIB,
  totalBytes: 4 * GIB,
});

describe("before a search", () => {
  it("explains it and waits to be asked", async () => {
    const { searches } = backend();
    show();
    await lookFor();
    expect(screen.getByText(/The files have to be read/)).toBeInTheDocument();
    expect(screen.getByText("Nothing is changed by looking.")).toBeInTheDocument();
    expect(screen.getByRole("combobox", { name: "Smallest size" })).toHaveDisplayValue("1 MiB");
    expect(searches).toHaveLength(0);
  });

  it("searches from the chosen size on", async () => {
    const { searches } = backend();
    show();
    await lookFor();
    await userEvent.selectOptions(screen.getByRole("combobox"), "100 KiB");
    await press("Look for duplicates");
    expect(searches.map(({ minBytes }) => minBytes)).toEqual([100 * 1024]);
  });

  it("shows the result and the size of a search that was made earlier", async () => {
    backend(report([group(1)], { minBytes: 10 * MIB }));
    show();
    await screen.findByRole("button", { name: "Search again" });
    expect(screen.getByRole("combobox")).toHaveDisplayValue("10 MiB");
    expect(groups()).toHaveTextContent("1.0 GiB can be freed");
  });
});

describe("a running search", () => {
  it("says what it is doing, step by step", async () => {
    const { searches } = backend();
    show();
    await lookFor();
    await press("Look for duplicates");
    expect(status()).toHaveTextContent("Preparing");
    expect(bar()).not.toHaveAttribute("aria-valuenow");
    expect(button("Cancel")).toHaveFocus();

    await searches[0]?.send(progress("comparing", 2));
    expect(status()).toHaveTextContent("Comparing files");
    expect(bar()).toHaveAttribute("aria-valuenow", "25");
    expect(screen.getByText("2 of 8 files")).toBeInTheDocument();

    await searches[0]?.send(progress("reading", 3));
    expect(status()).toHaveTextContent("Reading files");
    expect(bar()).toHaveAttribute("aria-valuenow", "75");
    expect(screen.getByText("3.0 GiB of 4.0 GiB")).toBeInTheDocument();
  });

  it("goes on while another tab is shown, and ends when the result is left", async () => {
    const { searches, cancel } = backend();
    const { setActive, unmount } = show();
    await lookFor();
    await press("Look for duplicates");
    setActive(false);
    await searches[0]?.send(progress("reading", 1));
    setActive(true);
    expect(cancel).not.toHaveBeenCalled();
    expect(bar()).toHaveAttribute("aria-valuenow", "25");
    unmount();
    expect(cancel).toHaveBeenCalledOnce();
  });

  it("works in StrictMode", async () => {
    const { searches, finish, cancel } = backend();
    show({ strict: true });
    await lookFor();
    await press("Look for duplicates");
    expect(searches).toHaveLength(1);
    await finish(0, report([group(1)]));
    expect(groups()).toBeInTheDocument();
    expect(cancel).not.toHaveBeenCalled();
  });

  it("is replaced by the result, which is read out", async () => {
    const { finish } = backend();
    show();
    await lookFor();
    await press("Look for duplicates");
    await finish(0, report([group(1)]));
    expect(screen.queryByRole("progressbar")).not.toBeInTheDocument();
    expect(status()).toHaveTextContent(
      "Search finished. 2 files have the same content. 1.0 GiB can be freed after emptying the trash if one of them stays.",
    );
    expect(button("Search again")).toHaveFocus();
  });

  it("keeps the old result while it runs and when it is cancelled", async () => {
    const { searches, cancel } = backend(report([group(1)]));
    show();
    await press((await screen.findByRole("button", { name: "Search again" })).textContent);
    expect(groups()).toBeInTheDocument();
    await press("Cancel");
    expect(cancel).toHaveBeenCalledOnce();
    expect(button("Cancelling…")).toHaveAttribute("aria-disabled", "true");
    await searches[0]?.send({ type: "cancelled" });
    expect(groups()).toBeInTheDocument();
    expect(status()).toHaveTextContent("Search cancelled.");
    expect(button("Search again")).toHaveFocus();
  });

  it("ignores what an older search still says", async () => {
    const { searches, finish } = backend();
    show();
    await lookFor();
    await press("Look for duplicates");
    await searches[0]?.send({ type: "cancelled" });
    await press("Look for duplicates");
    await searches[0]?.send(progress("reading", 4));
    await searches[0]?.send({ type: "failed", error: { code: "scan_failed", message: "old" } });
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(bar()).not.toHaveAttribute("aria-valuenow");
    await finish(1, report([group(1)]));
    expect(groups()).toBeInTheDocument();
  });

  it.each([
    ["an event", false],
    ["the command", true],
  ])("shows a failure that comes as %s, and tries again", async (_, rejects) => {
    const { state, searches } = backend(report([group(1)]));
    show();
    const again = await screen.findByRole("button", { name: "Search again" });
    const error = { code: "scan_failed", message: "Input/output error (os error 5)" } as const;
    if (rejects) state.startError = error;
    await userEvent.click(again);
    if (!rejects) await searches[0]?.send({ type: "failed", error });

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The search did not finish. The system reported: Input/output error (os error 5)",
    );
    expect(groups()).toBeInTheDocument();
    state.startError = null;
    await press("Try again");
    expect(searches).toHaveLength(2);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("says that the result of the scan is gone", async () => {
    const { state } = backend();
    state.listError = { code: "unknown_scan", message: "gone" };
    show();
    expect(await screen.findByRole("alert")).toHaveTextContent("no longer in memory");
  });
});

describe("a result", () => {
  async function showResult(result: DuplicateReport, options: { complete?: boolean } = {}) {
    const handles = backend(result);
    const view = show(options);
    await screen.findByRole("button", { name: "Search again" });
    return { ...handles, ...view };
  }

  const two = [group(1, 3), group(10)];

  it.each<[string, DuplicateReport, string]>([
    [
      "several groups",
      report(two, { reclaimable: exact(3 * GIB) }),
      "2 groups with 5 files have the same content. 3.0 GiB can be freed after emptying the trash if one file of each group stays.",
    ],
    [
      "a lower limit",
      report(two, { reclaimable: { type: "atLeast", bytes: GIB } }),
      "At least 1.0 GiB can be freed after emptying the trash if one file of each group stays.",
    ],
    [
      "an unknown amount",
      report(two, { reclaimable: { type: "unknown" } }),
      "How much space can be freed if one file of each group stays is unknown.",
    ],
    [
      "nothing to get back",
      report(two, { reclaimable: exact(0) }),
      "Nothing can be freed after emptying the trash if one file of each group stays.",
    ],
    [
      "one group",
      report([group(1)]),
      "2 files have the same content. 1.0 GiB can be freed after emptying the trash if one of them stays.",
    ],
    ["no group", report([]), "No two files of 1 MiB or more have the same content."],
  ])("says in words what %s amounts to", async (_, result, words) => {
    await showResult(result);
    expect(screen.getByText(/the same content/, { selector: "p" })).toHaveTextContent(words);
  });

  it("describes every file and leads to it", async () => {
    const { onShow } = await showResult(report([group(1)]));
    expect(within(groups()).getByRole("heading")).toHaveTextContent(
      "1.0 GiB can be freed 2 files, 1.0 GiB each",
    );
    const [first] = within(groups()).getAllByRole("listitem").slice(1);
    expect(first).toHaveTextContent("model.bin/data/copy-1Changed 22 Dec 2026");
    const [one, other] = within(groups()).getAllByRole("button", {
      name: "Show model.bin in its folder",
    });
    expect(other).toHaveAccessibleDescription("/data/copy-2");
    if (one) await userEvent.click(one);
    expect(onShow).toHaveBeenCalledWith({ directory: 1001, selected: { id: 1, child: 1 } });
    expect(within(groups()).getAllByRole("checkbox")).toHaveLength(2);
  });

  it("notes what matters about a file", async () => {
    const files = [
      copy(1, "/data/a.bin", {
        otherNames: ["/data/b.bin"],
        otherNameCount: 1,
        outsideNameCount: 2,
      }),
      copy(2, "/data/c.bin", { sharesSpace: true }),
      copy(3, "/data/kept/d.bin", { protected: "kept" }),
    ];
    await showResult(report([group(1, 3, { files })]));
    const list = groups();
    expect(list).toHaveTextContent("The same file also has this name:/data/b.bin");
    expect(list).toHaveTextContent(
      "Has 2 more names outside of the scanned folder, so removing it here frees nothing.",
    );
    expect(list).toHaveTextContent("Shares disk space with another file.");
    expect(list).toHaveTextContent("You chose to keep what is in this folder.");
  });

  it.each<[string, Partial<DuplicateFile>, Reclaimable, string]>([
    ["shared space", { sharesSpace: true }, exact(0), "These files share disk space"],
    ["names elsewhere", { outsideNameCount: 1 }, exact(0), "Names outside of the scanned folder"],
    ["protected files", { protected: "otherUser" }, exact(0), "have to stay."],
    ["unknown sharing", {}, { type: "unknown" }, "It cannot be told how much"],
  ])("says why a group with %s frees nothing", async (_, over, reclaimable, words) => {
    const files = [copy(1, "/data/a.bin", over), copy(2, "/data/b.bin", over)];
    await showResult(report([group(1, 2, { files, reclaimable })]));
    expect(groups()).toHaveTextContent(words);
    expect(groups()).not.toHaveTextContent("0 B");
  });

  it("shows five files of a long group, and the others on request", async () => {
    await showResult(report([group(1, 17, { fileCount: 20 })]));
    const shown = () => within(groups()).getAllByRole("button", { name: /in its folder/ }).length;
    expect(shown()).toBe(5);
    await press("Show 12 more files");
    expect(shown()).toBe(17);
    expect(groups()).toHaveTextContent("3 more files are not listed.");
    expect(button("Show fewer files")).toHaveFocus();
  });

  it("shows a group of six whole", async () => {
    await showResult(report([group(1, 6)]));
    expect(within(groups()).getAllByRole("button", { name: /in its folder/ })).toHaveLength(6);
  });

  const many = Array.from({ length: 130 }, (_, index) => group(index * 2 + 1));
  const headings = () => within(groups()).getAllByRole("heading");

  it("asks for 100 groups, and for more on request", async () => {
    const { asked } = await showResult(report(many));
    expect(headings()).toHaveLength(100);
    expect(screen.getByText("100 of 130 groups are listed.")).toBeInTheDocument();
    await press("Show more groups");
    expect(headings()).toHaveLength(130);
    expect(asked.at(-1)).toEqual({ offset: 100, limit: 100 });
    expect(headings()[100]).toHaveFocus();
    expect(screen.queryByRole("button", { name: "Show more groups" })).not.toBeInTheDocument();
  });

  it("is read again with as many groups each time the tab is opened", async () => {
    const { state, asked, setActive } = await showResult(report(many));
    await press("Show more groups");
    setActive(false);
    state.result = report(
      many.map((one) => ({ ...one, reclaimable: exact(0) })),
      { reclaimable: exact(0) },
    );
    asked.length = 0;
    await act(async () => {
      setActive(true);
      await Promise.resolve();
    });
    expect(asked).toEqual([
      { offset: 0, limit: 100 },
      { offset: 100, limit: 100 },
    ]);
    expect(headings()).toHaveLength(130);
    expect(headings()[0]).toHaveTextContent("Nothing can be freed");
  });

  it("says what was not looked at", async () => {
    await showResult(
      report([group(1)], {
        leftOutBytes: 2 * GIB,
        unreadableCount: 1,
        changedCount: 3,
        storeProblem: "the database is locked",
      }),
      { complete: false },
    );
    for (const words of [
      "2.0 GiB in folders of programs was left out",
      "1 file could not be read. Copies of it can be missing here.",
      "3 files changed since the scan and were not compared.",
      "Some folders could not be read.",
      "The system reported: the database is locked",
    ]) {
      expect(document.body).toHaveTextContent(words);
    }
  });

  it("keeps quiet about what does not apply", async () => {
    await showResult(report([group(1)]));
    expect(document.body).not.toHaveTextContent(/left out|could not be|since the scan/);
  });
});

describe("selecting files to remove", () => {
  function nth(elements: HTMLElement[], index: number): HTMLElement {
    const element = elements[index];
    if (!element) throw new Error(`there is no element ${String(index)}`);
    return element;
  }
  const box = (index: number) => nth(screen.getAllByRole("checkbox"), index);
  const boxes = () =>
    screen.getAllByRole("checkbox").map((one) => one.getAttribute("aria-checked") === "true");

  async function listed(one: DuplicateGroup) {
    backend(report([one]));
    show();
    await screen.findByRole("list", { name: "Groups of files with the same content" });
  }

  it("never selects the last file of a group, and says why", async () => {
    await listed(group(1, 3));
    await userEvent.click(box(0));
    await userEvent.click(box(1));
    expect(groups()).toHaveTextContent("2 files go to the trash, 1 stays.");
    expect(box(2)).toHaveAttribute("aria-disabled", "true");
    expect(box(2)).toHaveAccessibleDescription(/This one stays: at least one file/);

    await userEvent.click(box(2));
    expect(boxes()).toEqual([true, true, false]);

    // Another one can stay instead.
    await userEvent.click(box(0));
    expect(box(2)).not.toHaveAttribute("aria-disabled", "true");
  });

  it.each([
    ["a protected file", { protected: "kept" } as const],
    ["a file with a name outside of the scan", { outsideNameCount: 1 }],
  ])("has no checkbox for %s, which counts as staying", async (_, over) => {
    const one = group(1, 3);
    one.files[0] = copy(1, "/data/a/model.bin", over);
    await listed(one);
    expect(screen.getAllByRole("checkbox")).toHaveLength(2);
    await userEvent.click(box(0));
    await userEvent.click(box(1));
    expect(boxes()).toEqual([true, true]);
  });

  it("counts files that are not listed as staying", async () => {
    await listed(group(1, 2, { fileCount: 5 }));
    await userEvent.click(box(0));
    await userEvent.click(box(1));
    expect(boxes()).toEqual([true, true]);
    expect(groups()).toHaveTextContent("2 files go to the trash, 3 stay.");
  });

  it("keeps only the file that the user names, and shows all that it selects", async () => {
    await listed(group(1, 8));
    await userEvent.click(box(1));
    await userEvent.click(nth(screen.getAllByRole("button", { name: "Keep only this one" }), 1));
    expect(boxes()).toEqual([true, false, true, true, true, true, true, true]);
  });

  it("forgets the selection when it searches again", async () => {
    await listed(group(1, 3));
    await userEvent.click(box(0));
    await press("Search again");
    expect(boxes()).toEqual([false, false, false]);
  });
});
