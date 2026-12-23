import type { Analysis } from "@/bindings";
import { formatBytes } from "@/lib/format";
import { formatReclaimable } from "./describe";

/** What can be freed, in one or two sentences. */
export function summarize({ lowRisk, reclaimable, findings }: Analysis): string {
  if (findings.length === 0) return "Nothing that developer tools made was recognised here.";

  const low = formatReclaimable(lowRisk);
  const all = formatReclaimable(reclaimable);
  if (low === "nothing" && all === "nothing") {
    return "Nothing that was recognised here is suggested for removal.";
  }
  const first =
    low === "unknown"
      ? "How much can be freed at low risk is unknown."
      : low === "nothing"
        ? "Nothing can be freed at low risk."
        : `${capitalize(low)} can be freed at low risk: it can be built or downloaded again.`;

  if (all === "unknown") return `${first} How much more needs a look first is unknown.`;
  if (all === "nothing") return first;

  if (low === "nothing") return `${first} ${capitalize(all)} can be freed after a look.`;

  // The difference of two limits is not a limit of anything, so the total is named then.
  if (lowRisk.type !== "exact" || reclaimable.type === "unknown" || reclaimable.type === "atMost") {
    return `${first} Together with what needs a look first, ${all} can be freed.`;
  }
  const rest = reclaimable.bytes - lowRisk.bytes;
  const atLeast = reclaimable.type === "atLeast";
  if (rest <= 0) {
    return atLeast ? `${first} How much more needs a look first is unknown.` : first;
  }
  const amount = `${atLeast ? "at least " : ""}${formatBytes(rest)}`;
  return atLeast
    ? `${first} ${capitalize(amount)} more needs a look first.`
    : `${first} Another ${amount} needs a look first.`;
}

function capitalize(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}
