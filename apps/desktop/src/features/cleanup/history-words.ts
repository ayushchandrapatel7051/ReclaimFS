import type { CleanedItem, Whereabouts } from "@/bindings";
import { formatBytes, formatDate } from "@/lib/format";

const PLACES: Record<Whereabouts, string> = {
  inTrash: "In the trash.",
  gone: "Not in the trash any more, or changed there. The trash may have been emptied.",
  restored: "Put back.",
  purged: "Removed for good.",
  partlyPurged: "Removing it did not finish. What is left of it is still in the trash.",
  unreachable: "It was moved to the trash of its volume.",
  elsewhere: "It is in the history of another computer or user.",
  notMoved: "Not moved to the trash.",
  lost: "Lost track of it. After an interruption it was not in the trash and not at its old place.",
};

/** Whether there is something of it in the trash. The rest of what was partly removed can still go. */
export function isInTrash({ whereabouts }: CleanedItem): boolean {
  return whereabouts === "inTrash" || whereabouts === "partlyPurged";
}

/** Where something is now, and why something did not work. */
export function placeWords({ whereabouts, detail }: CleanedItem): string {
  return detail === null ? PLACES[whereabouts] : `${PLACES[whereabouts]} ${detail}`;
}

/** Its size, and when it was moved or was meant to be. */
export function sizeAndDate({ whereabouts, allocatedBytes, at }: CleanedItem): string {
  const when = whereabouts === "notMoved" ? "tried" : "moved to the trash";
  return `${formatBytes(allocatedBytes)}, ${when} ${formatDate(at)}`;
}
