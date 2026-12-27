import { mockIPC } from "@tauri-apps/api/mocks";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import type { CleanedItem, Whereabouts } from "@/bindings";
import { CleanupPage } from "./cleanup-page";
import { TrashNotice } from "./history-notice";

const GIB = 1024 ** 3;

function item(id: number, over: Partial<CleanedItem> = {}): CleanedItem {
  return {
    item: id,
    path: `/data/web-app/part-${String(id)}`,
    what: `Cache ${String(id)}`,
    allocatedBytes: GIB,
    at: Date.UTC(2026, 11, 20) / 1000,
    whereabouts: "inTrash",
    detail: null,
    ...over,
  };
}

/** A backend with this history. `calls` are the previews that were asked for. */
function show(items: CleanedItem[], inTrashBytes: number | null = 3 * GIB) {
  const state = { items, reads: 0 };
  const calls: { command: string; args: Record<string, unknown> }[] = [];
  mockIPC((command, payload) => {
    if (command === "get_cleanup_history") {
      state.reads += 1;
      return { items: state.items, inTrashBytes };
    }
    calls.push({ command, args: payload as Record<string, unknown> });
    // A preview that never comes is enough: the dialog has its own tests.
    return new Promise(() => undefined);
  });
  render(<CleanupPage onClose={() => undefined} />);
  return { state, calls };
}

const inTrash = () => screen.findByRole("list", { name: "In the trash" });
const button = (name: string) => screen.getByRole("button", { name });
const check = (name: string | RegExp) => screen.getByRole("checkbox", { name });

describe("the page of the cleanups", () => {
  it("shows an unknown total on both pages when a measurement fails", async () => {
    show([item(1), item(2, { whereabouts: "partlyPurged" })], null);
    render(<TrashNotice onOpen={() => undefined} />);
    await inTrash();
    expect(await screen.findByRole("button", { name: "Show what is in the trash" })).toBeVisible();
    expect(screen.getAllByText(/The total size is unknown/)).toHaveLength(2);
    expect(screen.queryByText("0 B")).not.toBeInTheDocument();
  });

  it("distinguishes an empty file from an unknown size", async () => {
    show([item(1, { allocatedBytes: 0 })], 0);
    await inTrash();
    expect(screen.getByText(/This space is not free yet/)).toHaveTextContent("0 B");
  });

  it("does not say the trash is empty if the volume is unreachable", async () => {
    show([item(1, { whereabouts: "unreachable" })], null);
    expect(await screen.findByText(/The total size is unknown/)).toBeVisible();
    expect(screen.queryByText(/Nothing that ReclaimFS moved/)).not.toBeInTheDocument();
  });

  it("lists what is in the trash apart from the rest", async () => {
    show([item(1), item(2, { whereabouts: "restored" })]);
    expect(within(await inTrash()).getAllByRole("listitem")).toHaveLength(1);
    expect(screen.getByRole("list", { name: "History" })).toHaveTextContent("Cache 2");
    expect(screen.getByText(/This space is not free yet/)).toHaveTextContent("3.0 GiB");
  });

  it.each<[Whereabouts, string | null, string]>([
    ["restored", null, "Put back."],
    ["purged", null, "Removed for good."],
    ["gone", null, "Not in the trash any more"],
    ["notMoved", "It has changed.", "Not moved to the trash. It has changed."],
    ["lost", null, "Lost track of it."],
    [
      "unreachable",
      "Its volume is not mounted.",
      "trash of its volume. Its volume is not mounted.",
    ],
  ])("says in words where %s is, and does not offer it", async (whereabouts, detail, words) => {
    show([item(1, { whereabouts, detail })]);
    expect(await screen.findByRole("list", { name: "History" })).toHaveTextContent(words);
    expect(screen.queryByRole("checkbox")).not.toBeInTheDocument();
    expect(screen.getByText("Nothing that ReclaimFS moved is in the trash now.")).toBeVisible();
  });

  it("offers what was only partly removed, so that the rest can go", async () => {
    const { calls } = show([item(1, { whereabouts: "partlyPurged" })]);
    expect(await inTrash()).toHaveTextContent("What is left of it is still in the trash.");
    await userEvent.click(check("Select Cache 1"));
    await userEvent.click(button("Remove for good"));
    expect(calls).toEqual([{ command: "preview_purge", args: { items: [1] } }]);
  });

  it("asks for nothing while nothing is selected", async () => {
    const { calls } = show([item(1)]);
    await inTrash();
    for (const name of ["Put back", "Remove for good"]) {
      expect(button(name)).toHaveAttribute("aria-disabled", "true");
      await userEvent.click(button(name));
    }
    expect(calls).toEqual([]);
  });

  it.each([
    ["Put back", [], "preview_restore", { beside: false, createFolders: false }],
    ["Put back", [/old name is taken/], "preview_restore", { beside: true, createFolders: false }],
    ["Put back", [/folder it was in/], "preview_restore", { beside: false, createFolders: true }],
    ["Remove for good", [], "preview_purge", {}],
  ])("%s with the choices %s calls %s", async (name, choices, command, args) => {
    const { calls } = show([item(1), item(2)]);
    await inTrash();
    for (const choice of choices) await userEvent.click(check(choice));
    await userEvent.click(check("Select all 2 in the trash"));
    await userEvent.click(button(name));
    expect(calls).toEqual([{ command, args: { items: [1, 2], ...args } }]);
  });

  it("shows that only a part is selected", async () => {
    show([item(1), item(2)]);
    await inTrash();
    await userEvent.click(check("Select Cache 1"));
    expect(check(/Select all/)).toHaveAttribute("aria-checked", "mixed");
    expect(screen.getByText("1 selected")).toBeInTheDocument();
  });

  it("reads the list again when the window gets the focus", async () => {
    const { state } = show([item(1)]);
    await inTrash();
    state.items = [item(1, { whereabouts: "gone" })];
    window.dispatchEvent(new Event("focus"));
    expect(await screen.findByRole("list", { name: "History" })).toHaveTextContent("Cache 1");
  });

  it("keeps the dialog open when the list changes below it", async () => {
    const { state } = show([item(1)]);
    await inTrash();
    await userEvent.click(check("Select Cache 1"));
    await userEvent.click(button("Remove for good"));
    state.items = [item(1, { whereabouts: "purged" })];
    window.dispatchEvent(new Event("focus"));
    // The page is hidden from screen readers while the dialog is open.
    expect(await screen.findByText("Removed for good.")).toBeInTheDocument();
    expect(screen.getByRole("dialog")).toBeInTheDocument();
  });

  it("shows a long list in parts, and selects all of it on request", async () => {
    show(Array.from({ length: 250 }, (_, index) => item(index + 1)));
    const list = await inTrash();
    expect(within(list).getAllByRole("listitem")).toHaveLength(100);
    await userEvent.click(button("Show 100 more"));
    expect(within(list).getAllByRole("listitem")[100]).toHaveFocus();
    await userEvent.click(button("Show 50 more"));
    expect(within(list).getAllByRole("listitem")).toHaveLength(250);
    await userEvent.click(check("Select all 250 in the trash"));
    expect(screen.getByText("250 selected")).toBeInTheDocument();
  });

  it("says what the page is for while it is empty", async () => {
    show([]);
    expect(await screen.findByText(/Nothing has been cleaned up yet/)).toBeVisible();
  });

  it("offers another try after a failure", async () => {
    let fails = true;
    mockIPC(() => {
      if (fails) {
        // Tauri rejects with the value itself, not with an `Error`.
        const failure: unknown = { code: "cleanup", message: "the journal cannot be used" };
        return Promise.reject(failure as Error);
      }
      return { items: [], inTrashBytes: 0 };
    });
    render(<CleanupPage onClose={() => undefined} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("the journal cannot be used");
    fails = false;
    await userEvent.click(button("Try again"));
    expect(await screen.findByText(/Nothing has been cleaned up yet/)).toBeVisible();
  });
});
