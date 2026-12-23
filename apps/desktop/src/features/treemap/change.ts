import type { Change } from "@/bindings";

/** The colour that a tile gets while comparing. */
export type Step = "shrunkMuch" | "shrunk" | "same" | "grown" | "grownMuch" | "new" | "unknown";

const MIB = 1024 * 1024;

/**
 * The step of a change, for a tile of `bytes` on a map of `whole` bytes.
 *
 * - Less than 1 MiB, which is less than is recorded, is the same. So is less than 1% of the size
 *   before, unless that is still 1% of the whole map.
 * - "A lot" takes a quarter of the size before and 1% of the whole map, so that a small folder that
 *   doubled stays quiet. A change of 5% of the whole map is a lot in any case, so that a huge folder
 *   that grew by many gigabytes does not.
 */
export function stepOf(change: Change | null, bytes: number, whole: number): Step {
  if (change?.type === "new") return "new";
  if (change?.type !== "known") return "unknown";
  const amount = Math.abs(change.bytes);
  const before = Math.max(1, bytes - change.bytes);
  const relative = amount / before;
  const share = amount / Math.max(1, whole);
  if (amount < MIB || (relative < 0.01 && share < 0.01)) return "same";
  const much = share >= 0.05 || (relative >= 0.25 && share >= 0.01);
  if (change.bytes > 0) return much ? "grownMuch" : "grown";
  return much ? "shrunkMuch" : "shrunk";
}
