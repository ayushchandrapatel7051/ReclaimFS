import type { Action, ItemResult, PreviewItem } from "@/bindings";
import { formatQuantity } from "@/lib/format";

export const TITLES: Record<Action, string> = {
  trash: "Move to the trash",
  purge: "Remove for good",
  restore: "Put back",
};

/** `3 folders`, `1 file`. Only copies are files. Both together are items. */
export function countOf(items: readonly PreviewItem[]): string {
  const files = items.filter(({ stays }) => stays !== null).length;
  const noun = files === 0 ? "folder" : files === items.length ? "file" : "item";
  return formatQuantity(items.length, noun);
}

/** What the button that acts says. */
export function actionLabel(action: Action, items: readonly PreviewItem[]): string {
  const count = countOf(items);
  if (action === "trash") return `Move ${count} to the trash`;
  return action === "purge" ? `Remove ${count} for good` : `Put back ${count}`;
}

const DONE: Record<Action, string> = {
  trash: "moved to the trash",
  purge: "removed for good",
  restore: "put back",
};

export const NOT_DONE: Record<Action, string> = {
  trash: "Not moved",
  purge: "Not removed",
  restore: "Not put back",
};

export const DONE_HEADINGS: Record<Action, string> = {
  trash: "Moved to the trash",
  purge: "Removed for good",
  restore: "Put back",
};

/** How a run ended, in one or two sentences. */
export function outcome(action: Action, items: readonly ItemResult[]): string {
  const done = items.filter(({ state }) => state === "done").length;
  const unsure = items.filter(({ state }) => state === "started").length;
  const rest = items.length - done - unsure;
  const first =
    done === 0
      ? `Nothing was ${DONE[action]}.`
      : `${formatQuantity(done, "item")} ${done === 1 ? "was" : "were"} ${DONE[action]}.`;
  const parts = [first];
  if (rest > 0) parts.push(`${formatQuantity(rest, "item")} ${rest === 1 ? "was" : "were"} not.`);
  // It is looked for again before the next cleanup, and the history then says where it is.
  if (unsure > 0) parts.push(`For ${formatQuantity(unsure, "item")} it is not certain.`);
  return parts.join(" ");
}
