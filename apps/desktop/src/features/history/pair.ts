import type { Snapshot, SnapshotId } from "@/bindings";
import { previousOf } from "./describe";

/** What was chosen. `null` stands for the usual choice. */
export interface Choice {
  earlier: SnapshotId | null;
  later: SnapshotId | null;
}

export interface Pair {
  earlier: Snapshot;
  later: Snapshot;
}

/**
 * The two scans to compare, of a list that is newest first. Usually the present result and the one
 * before it. A choice that no longer works, because a scan was removed or the earlier one would not be
 * earlier, gives way to the usual one. `null` if there are not two scans.
 */
export function pairOf(
  snapshots: Snapshot[],
  current: SnapshotId | null,
  choice: Choice,
): Pair | null {
  const find = (id: SnapshotId | null) => snapshots.find((snapshot) => snapshot.id === id);
  let later = find(choice.later) ?? find(current) ?? snapshots[0];
  // Nothing is older than the oldest.
  if (later === snapshots.at(-1)) later = snapshots[0];
  if (!later) return null;
  const chosen = find(choice.earlier);
  const earlier =
    chosen && snapshots.indexOf(chosen) > snapshots.indexOf(later)
      ? chosen
      : previousOf(snapshots, later.id);
  return earlier ? { earlier, later } : null;
}

/**
 * Makes a scan the one to compare from. The other one stays if it is newer. The newest scan has
 * nothing after it, so it is compared with the one before it.
 */
export function compareFrom(snapshots: Snapshot[], pair: Pair, id: SnapshotId): Choice {
  if (id === snapshots[0]?.id) return { earlier: null, later: id };
  const at = snapshots.findIndex((snapshot) => snapshot.id === id);
  const stays = at > snapshots.indexOf(pair.later);
  return { earlier: id, later: stays ? pair.later.id : (snapshots[0]?.id ?? null) };
}
