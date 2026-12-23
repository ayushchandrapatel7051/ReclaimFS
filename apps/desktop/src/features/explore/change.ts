import type { Change } from "@/bindings";
import { formatDifference } from "@/lib/format";

/** The change in a few words. `null` if nothing is known about it. */
export function changeText(change: Change | null): string | null {
  switch (change?.type) {
    case "known": {
      const text = formatDifference(change.bytes);
      return change.bytes === 0 ? "No change" : text;
    }
    case "new":
      return "New";
    default:
      return null;
  }
}

/** Says what the few words leave open. `moment` is when the earlier scan was made. */
export function changeNote(change: Change | null, moment: string): string {
  switch (change?.type) {
    case "known":
      return change.exact
        ? `Compared with ${moment}`
        : `Compared with ${moment}. About, because something could not be read then or now.`;
    case "new":
      return `Not there or small on ${moment}`;
    case "small":
      return "Too small to be recorded";
    default:
      return "Not measured";
  }
}
