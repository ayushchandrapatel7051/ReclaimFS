import { describe, expect, it } from "vitest";
import type { Action, ItemResult, ItemState, PreviewItem } from "@/bindings";
import { actionLabel, outcome } from "./dialog-words";

const folder = { stays: null } as PreviewItem;
const copy = { stays: "/data/report.pdf" } as PreviewItem;

describe("the button that acts", () => {
  it.each<[Action, PreviewItem[], string]>([
    ["trash", [folder, folder, folder], "Move 3 folders to the trash"],
    ["trash", [copy], "Move 1 file to the trash"],
    ["purge", [folder, copy], "Remove 2 items for good"],
    ["restore", [folder], "Put back 1 folder"],
  ])("says what it does: %s", (action, items, label) => {
    expect(actionLabel(action, items)).toBe(label);
  });
});

describe("the end of a run", () => {
  const results = (...states: ItemState[]) => states.map((state) => ({ state }) as ItemResult);

  it.each<[Action, ItemState[], string]>([
    ["trash", ["done", "done"], "2 items were moved to the trash."],
    ["trash", ["done", "skipped"], "1 item was moved to the trash. 1 item was not."],
    ["purge", ["failed", "lost"], "Nothing was removed for good. 2 items were not."],
    ["trash", ["done", "started"], "1 item was moved to the trash. For 1 item it is not certain."],
    ["restore", ["done"], "1 item was put back."],
  ])("counts only what is done: %s %j", (action, states, sentence) => {
    expect(outcome(action, results(...states))).toBe(sentence);
  });
});
