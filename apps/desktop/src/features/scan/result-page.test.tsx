import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "@/app";
import type { ExploreViewProps } from "@/features/explore/explore-view";
import { installBackend } from "@/test/backend";
import { file, folder, GIB, unreadableFolder } from "@/test/disk";

// The explorer has its own tests. This stand-in shows where the page says the user is.
vi.mock("@/features/explore/explore-view", () => ({
  ExploreView: ({ location, onNavigate, history, since, onSince, onGone }: ExploreViewProps) => (
    <>
      <p>
        open {location.directory}, highlighted {location.selected?.child ?? "nothing"}
      </p>
      <button
        type="button"
        onClick={() => {
          onNavigate({ directory: 1, selected: null });
        }}
      >
        Open a folder
      </button>
      <p>
        {history?.snapshots.length ?? 0} scans, compared with {since ?? "nothing"}
      </p>
      <button
        type="button"
        onClick={() => {
          onSince(history?.snapshots[1]?.id ?? null);
        }}
      >
        Compare
      </button>
      <button
        type="button"
        onClick={() => {
          if (since !== null) onGone(since);
        }}
      >
        It is gone
      </button>
    </>
  ),
}));

/** /data (0), models (1), llama.gguf (2), private (3). */
const disk = () =>
  folder("/data", [
    folder("models", [file("llama.gguf", 2 * GIB)]),
    unreadableFolder("private", "Permission denied (os error 13)"),
  ]);

async function open() {
  installBackend({ disk: disk() });
  render(<App />);
  await userEvent.click(screen.getByRole("button", { name: "Scan a folder" }));
  await screen.findByRole("tablist", { name: "Result" });
}

const tab = (name: string) => screen.getByRole("tab", { name });

describe("result page", () => {
  it("opens on the scanned folder", async () => {
    await open();
    expect(tab("Folders")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("tabpanel")).toHaveTextContent("open 0, highlighted nothing");
  });

  it("keeps the place when the tabs change", async () => {
    await open();
    await userEvent.click(screen.getByRole("button", { name: "Open a folder" }));
    await userEvent.click(tab("About this scan"));
    expect(screen.queryByText(/^open /)).not.toBeInTheDocument();
    await userEvent.click(tab("Folders"));
    expect(screen.getByRole("tabpanel")).toHaveTextContent("open 1,");
  });

  it("forgets an earlier scan that was removed meanwhile", async () => {
    await open();
    const scans = async () => {
      const text = (await screen.findByText(/[1-9]\d* scans, compared with/)).textContent;
      return { count: Number.parseInt(text), text };
    };
    const { count } = await scans();
    await userEvent.click(screen.getByRole("button", { name: "Compare" }));
    expect((await scans()).text).not.toContain("nothing");
    await userEvent.click(screen.getByRole("button", { name: "It is gone" }));
    expect((await scans()).text).toBe(`${String(count - 1)} scans, compared with nothing`);
  });

  it("leads from the header to what could not be read", async () => {
    await open();
    await userEvent.click(screen.getByRole("button", { name: "1 folder could not be read" }));
    expect(tab("About this scan")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("tabpanel")).toHaveFocus();
    expect(screen.getByRole("list", { name: "Unreadable folders" })).toHaveTextContent(
      "/data/privatePermission denied",
    );
  });

  it("shows a large file in its folder", async () => {
    await open();
    await userEvent.click(tab("Large files"));
    await userEvent.click(
      await screen.findByRole("button", { name: "Show llama.gguf in its folder" }),
    );
    expect(tab("Folders")).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("tabpanel")).toHaveTextContent("open 1, highlighted 2");
    expect(screen.getByRole("tabpanel")).toHaveFocus();
  });

  it("keeps the choice of size when the tabs change, and hides the table meanwhile", async () => {
    await open();
    await userEvent.click(tab("Large files"));
    const smallest = () => screen.getByRole("combobox", { name: "Smallest size" });
    await userEvent.selectOptions(smallest(), "1 GiB");
    await userEvent.click(tab("Folders"));
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
    await userEvent.click(tab("Large files"));
    expect(smallest()).toHaveDisplayValue("1 GiB");
  });

  it("warns that large files can be missing from an incomplete scan", async () => {
    await open();
    await userEvent.click(tab("Large files"));
    expect(screen.getByRole("tabpanel")).toHaveTextContent("Large files in them are not listed.");
  });
});
