import type {
  DuplicateFile,
  DuplicateGroup,
  DuplicateReport,
  Protection,
  Reclaimable,
} from "@/bindings";
import { formatBytes, formatCount, formatQuantity } from "@/lib/format";

/** Whole numbers, such as `1 MiB`: these are limits to choose from, not measurements. */
export function sizeChoice(bytes: number): string {
  return formatBytes(bytes).replace(".0 ", " ");
}

/** An amount that can be freed, as the start of a sentence. `null` if nothing is certain about it. */
export function comesBack(amount: Reclaimable): string | null {
  if (amount.type === "unknown") return null;
  const { type, bytes } = amount;
  if (type === "exact") return bytes === 0 ? "Nothing" : formatBytes(bytes);
  if (type === "atMost") return `Up to ${formatBytes(bytes)}`;
  // A lower limit of nothing says nothing.
  return bytes === 0 ? null : `At least ${formatBytes(bytes)}`;
}

/** What a search found, in two sentences. The second one is split around the amount. */
export function summary({ groupCount, fileCount, reclaimable, minBytes }: DuplicateReport) {
  if (groupCount === 0) {
    return {
      found: `No two files of ${sizeChoice(minBytes)} or more have the same content.`,
      amount: null,
      after: "",
    };
  }
  const found =
    groupCount === 1
      ? `${formatCount(fileCount)} files have the same content.`
      : `${formatCount(groupCount)} groups with ${formatQuantity(fileCount, "file")} have the same content.`;
  const stays = groupCount === 1 ? "one of them stays" : "one file of each group stays";
  const amount = comesBack(reclaimable);
  return amount === null
    ? { found, amount: null, after: `How much space can be freed if ${stays} is unknown.` }
    : { found, amount, after: ` can be freed after emptying the trash if ${stays}.` };
}

/** Why a file has to stay. */
export const PROTECTIONS: Record<Protection, string> = {
  kept: "You chose to keep what is in this folder.",
  otherUser: "It belongs to another user.",
};

/** Why a group frees nothing, or why nobody knows what it frees. `null` if it frees something. */
export function whyNothing({ reclaimable, files }: DuplicateGroup): string | null {
  if (comesBack(reclaimable) === null) {
    return "It cannot be told how much of their disk space other files use as well.";
  }
  if (reclaimable.type !== "exact" || reclaimable.bytes > 0) return null;
  const has = (test: (file: DuplicateFile) => boolean) => files.some(test);
  if (files.every((file) => file.protected !== null)) return "All of these files have to stay.";
  const reasons = [
    has((file) => file.sharesSpace) && "These files share disk space, which stays in use.",
    has((file) => file.outsideNameCount > 0) &&
      "Names outside of the scanned folder keep disk space in use.",
  ].filter((reason) => reason !== false);
  return reasons.join(" ") || "Removing files of this group would free no disk space.";
}
