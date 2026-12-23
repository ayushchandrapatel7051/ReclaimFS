import type { Snapshot } from "@/bindings";
import { formatDateTime } from "@/lib/format";

/** What people call a snapshot: the moment of the scan, for example `22 Dec 2026, 14:05`. */
export function momentOf({ takenAt }: Snapshot): string {
  return formatDateTime(new Date(takenAt * 1000));
}

/** The newest snapshot before the one of the result, which most questions are about. */
export function previousOf(snapshots: Snapshot[], current: number | null): Snapshot | null {
  const at = snapshots.findIndex(({ id }) => id === current);
  // Without one of its own, the result is newer than all of them.
  return snapshots[at + 1] ?? null;
}
