import type { Reclaimable } from "@/bindings";
import { formatBytes } from "@/lib/format";

/** What removing something frees: `1.5 GiB`, `at least` or `up to 1.5 GiB`, `nothing` or `unknown`. */
export function formatReclaimable(amount: Reclaimable): string {
  if (amount.type === "unknown") return "unknown";
  const { type, bytes } = amount;
  if (type === "exact") return bytes === 0 ? "nothing" : formatBytes(bytes);
  if (type === "atMost") return `up to ${formatBytes(bytes)}`;
  // A lower limit of nothing says nothing.
  return bytes === 0 ? "unknown" : `at least ${formatBytes(bytes)}`;
}

/** The number in it. Only for sorting and drawing, never to say that something frees 0 B. */
export function bytesOf(amount: Reclaimable): number {
  return amount.type === "unknown" ? 0 : amount.bytes;
}
