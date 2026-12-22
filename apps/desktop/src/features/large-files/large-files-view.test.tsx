import { mockIPC } from "@tauri-apps/api/mocks";
import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { LargeFile, LargeFiles } from "@/bindings";
import type { Location } from "@/features/explore/location";
import { LargeFilesView } from "./large-files-view";

const MIB = 1024 ** 2;
const GIB = 1024 * MIB;

function largeFile(id: number, path: string, over: Partial<LargeFile> = {}): LargeFile {
  return {
    id,
    directory: 1,
    path,
    allocatedBytes: 2 * GIB,
    apparentBytes: 2 * GIB,
    modified: Date.UTC(2026, 11, 22, 12) / 1000,
    hardLinked: false,
    ...over,
  };
}

const found = (files: LargeFile[], count = files.length): LargeFiles => ({
  count,
  allocatedBytes: count * 2 * GIB,
  files,
});

interface Question {
  minBytes: number;
  limit: number;
  answer: (files: LargeFiles) => void;
  fail: (error: object) => void;
}

/** A backend that answers when the test says so. */
function show(onShow = vi.fn<(location: Location) => void>()) {
  const questions: Question[] = [];
  mockIPC((command, payload) => {
    if (command !== "list_large_files") throw new Error(`unexpected command ${command}`);
    const { minBytes, limit } = payload as { minBytes: number; limit: number };
    return new Promise((resolve, reject) => {
      questions.push({ minBytes, limit, answer: resolve, fail: reject });
    });
  });
  render(<LargeFilesView scanId={1} onShow={onShow} />);
  async function answer(index: number, files: LargeFiles) {
    await act(async () => {
      questions[index]?.answer(files);
      await Promise.resolve();
    });
  }
  async function fail(index: number, code: string, message: string) {
    await act(async () => {
      questions[index]?.fail({ code, message });
      await Promise.resolve();
    });
  }
  return { questions, answer, fail, onShow };
}

const choose = (size: string) =>
  userEvent.selectOptions(screen.getByRole("combobox", { name: "Smallest size" }), size);
const table = () => screen.getByRole("table", { name: "Large files" });

describe("large files", () => {
  it("asks for at most 500 files from 100 MiB on, and offers other sizes", () => {
    const { questions } = show();
    expect(screen.getByText("Looking for large files…")).toBeInTheDocument();
    expect(questions[0]).toMatchObject({ minBytes: 100 * MIB, limit: 500 });
    expect(screen.getByRole("combobox")).toHaveDisplayValue("100 MiB");
    expect(screen.getAllByRole("option").map((option) => option.textContent)).toEqual([
      "10 MiB",
      "100 MiB",
      "500 MiB",
      "1 GiB",
      "5 GiB",
    ]);
  });

  it("lists each file with its folder, size and date", async () => {
    const { answer, onShow } = show();
    await answer(0, found([largeFile(7, "/data/models/llama.gguf")]));
    expect(screen.getByRole("status")).toHaveTextContent(
      "1 file uses 100 MiB or more, 2.0 GiB in total.",
    );
    const row = within(table()).getAllByRole("row")[1];
    for (const part of ["llama.gguf", "/data/models", "2.0 GiB", "22 Dec 2026"]) {
      expect(row).toHaveTextContent(part);
    }
    expect(row).not.toHaveTextContent("other names");

    await userEvent.click(screen.getByRole("button", { name: "Show llama.gguf in its folder" }));
    expect(onShow).toHaveBeenCalledWith({ directory: 1, selected: { id: 7, child: 7 } });
  });

  it("marks a file with several names", async () => {
    const { answer } = show();
    await answer(0, found([largeFile(7, "/data/backup.tar", { hardLinked: true })]));
    expect(table()).toHaveTextContent("Removing only this one frees nothing.");
  });

  it("says how many files are not listed", async () => {
    const { answer } = show();
    await answer(0, found([largeFile(1, "/data/a"), largeFile(2, "/data/b")], 1502));
    expect(screen.getByRole("status")).toHaveTextContent(
      "The largest 2 are listed, 1,500 are not.",
    );
  });

  it("says when no file is that large", async () => {
    const { answer } = show();
    await answer(0, found([]));
    expect(screen.getByRole("status")).toHaveTextContent("No file uses 100 MiB or more.");
    expect(screen.queryByRole("table")).not.toBeInTheDocument();
  });

  it("keeps the old list while a new one is read, and drops late answers", async () => {
    const { answer } = show();
    await answer(0, found([largeFile(1, "/data/old")]));
    await choose("1 GiB");
    await choose("5 GiB");
    expect(table()).toHaveTextContent("old");
    expect(screen.getByRole("status")).toHaveTextContent("100 MiB or more");
    expect(table().closest("[aria-busy]")).toHaveAttribute("aria-busy", "true");

    await answer(2, found([largeFile(3, "/data/newest")]));
    await answer(1, found([largeFile(2, "/data/late")]));
    expect(table()).toHaveTextContent("newest");
    expect(table()).not.toHaveTextContent("late");
    expect(screen.getByRole("status")).toHaveTextContent("5 GiB or more");
  });

  it("shows what the system reported and tries again", async () => {
    const { questions, answer, fail } = show();
    await fail(0, "scan_failed", "out of memory");
    expect(screen.getByRole("alert")).toHaveTextContent("The system reported: out of memory");
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(questions).toHaveLength(2);
    await answer(1, found([]));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("points at a new scan when the result is gone", async () => {
    const { fail } = show();
    await fail(0, "unknown_scan", "this scan is no longer in memory");
    expect(screen.getByRole("alert")).toHaveTextContent("no longer in memory. Use Scan again");
    expect(screen.queryByRole("button", { name: "Try again" })).not.toBeInTheDocument();
  });
});
