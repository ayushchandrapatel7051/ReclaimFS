import { mockIPC } from "@tauri-apps/api/mocks";
import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CleanupEvent, CleanupPreview, PreviewItem, RunReport } from "@/bindings";
import { previewCleanup } from "./cleanup";
import { CleanupDialog } from "./cleanup-dialog";

const GIB = 1024 ** 3;

const item = (over: Partial<PreviewItem> = {}): PreviewItem => ({
  item: null,
  path: "/data/web-app/node_modules",
  what: "npm packages",
  goesTo: "/home/user/.local/share/Trash",
  stays: null,
  allocatedBytes: GIB,
  reclaimable: { type: "atLeast", bytes: GIB },
  risk: "low",
  reasons: [],
  evidence: ["package.json is next to it."],
  restoration: { command: "npm ci", downloads: true },
  ...over,
});

const preview = (over: Partial<CleanupPreview> = {}): CleanupPreview => ({
  action: "trash",
  code: "abc",
  items: [item()],
  leftOut: [],
  freedNow: { type: "exact", bytes: 0 },
  freedAfterEmptying: { type: "atLeast", bytes: GIB },
  expiresAt: Math.floor(Date.now() / 1000) + 900,
  ...over,
});

interface Answers {
  previews?: (CleanupPreview | Promise<never>)[];
  run?: (send: (event: CleanupEvent) => void) => void;
}

/** Shows the dialog over answers that are given by hand. Returns what was asked of the Rust side. */
function show({ previews = [preview()], run }: Answers = {}) {
  const commands: string[] = [];
  let asked = 0;
  mockIPC((command, payload) => {
    commands.push(command);
    if (command === "preview_cleanup") {
      return previews[Math.min(asked++, previews.length - 1)];
    }
    if (command === "run_cleanup") {
      const { onEvent } = payload as { onEvent: { onmessage: (event: CleanupEvent) => void } };
      run?.((event) => {
        onEvent.onmessage(event);
      });
    }
    return null;
  });
  const onClose = vi.fn<(changed: boolean) => void>();
  const onScanAgain = vi.fn();
  render(
    <CleanupDialog ask={() => previewCleanup(1, [])} onClose={onClose} onScanAgain={onScanAgain} />,
  );
  return { commands, onClose, onScanAgain };
}

const button = (name: string | RegExp) => screen.findByRole("button", { name });
const act1 = () => button("Move 1 folder to the trash");

afterEach(() => {
  vi.useRealTimers();
});

describe("the preview", () => {
  it("shows what needs a look first and open, and low risk folded", async () => {
    const look = item({
      path: "/data/old-shop/dist",
      what: "Website build output",
      risk: "review",
      reasons: ["Nothing in it proves what it is."],
    });
    show({ previews: [preview({ items: [item(), look] })] });
    await button("Move 2 folders to the trash");

    const headings = screen.getAllByRole("heading", { level: 3 }).map((one) => one.textContent);
    expect(headings).toEqual(["Needs a look first (1)", "Low risk (1)"]);
    const [first, second] = screen.getAllByRole("list", { name: "Recognised by" });
    expect(first).toBeVisible();
    expect(second).not.toBeVisible();
    expect(screen.getByText("/data/web-app/node_modules")).toBeVisible();
    expect(screen.getByText(/^Only your own programs can be checked/)).toBeVisible();
  });

  it("keeps the two amounts apart and never rounds a lower limit up to an amount", async () => {
    show();
    await act1();
    expect(screen.getByText("Freed now:").parentElement).toHaveTextContent("Freed now: nothing");
    expect(screen.getByText("After emptying the trash:").parentElement).toHaveTextContent(
      "at least 1.0 GiB",
    );
  });

  it("explains an upper limit", async () => {
    show({ previews: [preview({ freedAfterEmptying: { type: "atMost", bytes: GIB } })] });
    await act1();
    expect(screen.getByText("After emptying the trash:").parentElement).toHaveTextContent(
      "up to 1.0 GiB",
    );
    expect(screen.getByText(/so less may come back\.$/)).toBeVisible();
  });

  it("says why something is left out, and offers nothing when that is all", async () => {
    const leftOut = [{ path: "/data/ml-lab/.venv", allocatedBytes: GIB, reasons: ["Kept."] }];
    show({ previews: [preview({ items: [], leftOut })] });
    await button("Close");
    expect(screen.getByRole("list", { name: "Why it stays" })).toHaveTextContent("Kept.");
    expect(screen.getAllByRole("button")).toHaveLength(1);
    expect(screen.queryByText("Freed now:")).not.toBeInTheDocument();
  });

  it("says in plain words that removing for good cannot be undone", async () => {
    const purge = preview({
      action: "purge",
      items: [item({ item: 3, goesTo: null, risk: "review", evidence: [] })],
    });
    show({ previews: [purge] });
    await button("Remove 1 folder for good");
    expect(screen.getByRole("dialog", { name: "Remove for good" })).toHaveTextContent(
      "This cannot be undone.",
    );
    expect(screen.queryByText(/Needs a look first/)).not.toBeInTheDocument();
  });

  it.each([
    ["Cancel", "{Enter}"],
    ["Escape", "{Escape}"],
  ])("changes nothing with %s, which makes it void", async (_, key) => {
    const { commands, onClose } = show();
    await act1();
    expect(await button("Cancel")).toHaveFocus();
    await userEvent.keyboard(key);
    expect(onClose).toHaveBeenCalledWith(false);
    expect(commands).toContain("cancel_cleanup");
    expect(commands).not.toContain("run_cleanup");
  });

  it("stops looking when it is closed before the answer", async () => {
    const { commands, onClose } = show({ previews: [new Promise<never>(() => undefined)] });
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onClose).toHaveBeenCalledWith(false);
    expect(commands).toContain("cancel_cleanup");
  });
});

describe("an old preview", () => {
  it("asks for a new one once 15 minutes have passed", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { commands } = show();
    await act1();
    await act(() => vi.advanceTimersByTimeAsync(15 * 60 * 1000));

    expect(screen.queryByRole("button", { name: /^Move/ })).not.toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("no longer valid");
    vi.useRealTimers();
    await userEvent.click(await button("Check again"));
    expect(commands.filter((command) => command === "preview_cleanup").length).toBeGreaterThan(1);
  });

  it("is noticed at the click when the timer is late", async () => {
    const { commands } = show();
    const move = await act1();
    vi.spyOn(Date, "now").mockReturnValue(Date.now() + 16 * 60 * 1000);
    await userEvent.click(move);
    expect(await button("Check again")).toBeInTheDocument();
    expect(commands).not.toContain("run_cleanup");
    vi.restoreAllMocks();
  });

  it("asks for a new one if the Rust side says so", async () => {
    const { onClose } = show({
      run: () => {
        // eslint-disable-next-line @typescript-eslint/only-throw-error -- a command rejects so
        throw { code: "preview_outdated", message: "this preview is no longer valid" };
      },
    });
    await userEvent.click(await act1());
    expect(await button("Check again")).toBeInTheDocument();
    await userEvent.click(await button("Cancel"));
    expect(onClose).toHaveBeenCalledWith(false);
  });
});

describe("a run", () => {
  const report: RunReport = {
    action: "trash",
    items: [
      {
        item: 1,
        path: "/data/web-app/node_modules",
        what: "npm packages",
        allocatedBytes: GIB,
        state: "skipped",
        detail: "A program is using it.",
      },
    ],
    stopped: "It was cancelled.",
    expected: { type: "exact", bytes: 0 },
    measuredBytes: null,
  };

  it("says which item it is at, can be stopped, and cannot be closed", async () => {
    let send: (event: CleanupEvent) => void = () => undefined;
    const { commands, onClose } = show({
      run: (to) => {
        send = to;
      },
    });
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveAccessibleDescription("Nothing is changed until you agree.");
    await userEvent.click(await act1());
    // From here on something may have been changed.
    expect(dialog).toHaveAccessibleDescription("What you agreed to in the preview.");
    act(() => {
      send({ type: "progress", done: 1, total: 3, current: "/data/cli-tool/target" });
    });
    expect(screen.getByText("Item 2 of 3")).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    expect(onClose).not.toHaveBeenCalled();

    await userEvent.click(await button("Stop after this item"));
    expect(commands).toContain("cancel_cleanup");
    expect(await button("Stopping after this item…")).toHaveAttribute("aria-disabled", "true");

    act(() => {
      send({ type: "finished", report });
    });
    const result = screen.getByRole("region", { name: "Result of the cleanup" });
    expect(result).toHaveTextContent("Nothing was moved to the trash. 1 item was not.");
    expect(result).toHaveTextContent("It stopped early. It was cancelled.");
    const rest = within(result).getByRole("list", { name: "Not moved" });
    expect(rest).toHaveTextContent("A program is using it.");
  });

  it("shows a stop before the first item as cancelled, not as a failure", async () => {
    let send: (event: CleanupEvent) => void = () => undefined;
    const { onClose } = show({
      run: (to) => {
        send = to;
      },
    });
    await userEvent.click(await act1());
    expect(screen.getByText("Checking everything again…")).toBeInTheDocument();
    await userEvent.click(await button("Stop"));
    act(() => {
      const error = { code: "cleanup_failed", message: "the cleanup was cancelled" } as const;
      send({ type: "failed", error });
    });
    expect(screen.getByRole("dialog")).toHaveTextContent("Cancelled. Nothing was changed.");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    await userEvent.click(await button("Close"));
    expect(onClose).toHaveBeenCalledWith(false);
  });

  it("says when the preview is replaced before it arrives", async () => {
    // eslint-disable-next-line @typescript-eslint/prefer-promise-reject-errors -- a command rejects so
    const outdated = Promise.reject({ code: "preview_outdated", message: "" });
    show({ previews: [outdated, preview()] });
    expect(await screen.findByRole("alert")).toHaveTextContent("no longer valid");
    await userEvent.click(await button("Check again"));
    await act1();
  });

  it("shows the expected and the measured amount of a purge", async () => {
    show({
      previews: [preview({ action: "purge" })],
      run: (send) => {
        send({
          type: "finished",
          report: {
            ...report,
            action: "purge",
            stopped: null,
            expected: { type: "atLeast", bytes: 2 * GIB },
            measuredBytes: GIB,
          },
        });
      },
    });
    await userEvent.click(await button("Remove 1 folder for good"));
    const result = await screen.findByRole("region", { name: "Result of the cleanup" });
    expect(result).toHaveTextContent("Expected to be freed: at least 2.0 GiB");
    expect(result).toHaveTextContent("Measured: 1.0 GiB");
    expect(result).toHaveTextContent("Open files, snapshots");
  });

  it.each([
    ["Close", 0],
    ["Scan again", 1],
  ])("ends with %s, which says that something was tried", async (name, scans) => {
    const { onClose, onScanAgain } = show({
      run: (send) => {
        send({ type: "finished", report });
      },
    });
    await userEvent.click(await act1());
    await userEvent.click(await button(name));
    expect(onClose).toHaveBeenCalledWith(true);
    expect(onScanAgain).toHaveBeenCalledTimes(scans);
  });
});
