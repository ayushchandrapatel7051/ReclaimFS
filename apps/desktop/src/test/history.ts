import type {
  Change,
  Comparison,
  ComparisonReport,
  FileChange,
  FileChanges,
  Growth,
  Place,
  Snapshot,
} from "@/bindings";
import { DAY, GIB, MIB, NOW, pathOf, type Entry } from "./disk";

/** The smallest folder and the smallest file that a snapshot holds. */
const FOLDER_BYTES = MIB;
const FILE_BYTES = 16 * MIB;

/** How many days ago the earlier scans of the invented disk were, the newest last. */
const DAYS_AGO = [62, 34, 27, 20, 13, 7, 6, 5, 4, 3, 2, 1];

/**
 * Files that were smaller or not there: the size they had so many days ago. Everything that is not here
 * was always as it is now.
 */
const GROWN: Record<string, (bytes: number, days: number) => number> = {
  "/data/ml-lab/models/qwen-7b-q5.gguf": (bytes, days) => (days >= 1 ? 0 : bytes),
  "/data/downloads/linux-desktop (1).iso": (bytes, days) => (days >= 5 ? 0 : bytes),
  "/data/downloads/embedder (1).safetensors": (bytes, days) => (days >= 5 ? 0 : bytes),
  "/data/logs/server.log": (bytes, days) => bytes * Math.max(0, 1 - days / 40),
  "/data/holiday.mkv": (bytes, days) => (days >= 3 ? 0 : bytes),
};
for (let step = 1; step <= 8; step += 1) {
  const written = 40 - 5 * step;
  GROWN[`/data/ml-lab/models/checkpoints/step-${String(step)}000.pt`] = (bytes, days) =>
    days >= written ? 0 : bytes;
}

/** Files that were there until so many days ago. */
const GONE = [
  { path: "/data/downloads/holiday.mkv", bytes: 7.8 * GIB, until: 3 },
  { path: "/data/backups/2026-10.tar.zst", bytes: 5.7 * GIB, until: 2 },
  { path: "/data/downloads/game-setup.bin", bytes: 1.9 * GIB, until: 13 },
];
const MOVED = [{ from: "/data/downloads/holiday.mkv", to: "/data/holiday.mkv", at: 3 }];

/** A path of a snapshot, with the folder around it. */
interface Recorded {
  path: string;
  parent: string | null;
  bytes: number;
  isFolder: boolean;
}

const parentOf = (path: string, root: string): string | null =>
  path === root
    ? null
    : path === "/" || (path === "/data" && !root.startsWith("/"))
      ? root
      : path.slice(0, path.lastIndexOf("/")) || "/";

/** Everything that a scan so many days ago recorded, a folder before what is in it. */
function recordedAt(entries: Entry[], days: number): Map<string, Recorded> {
  const root = entries[0] ? pathOf(entries[0]) : "";
  const found = new Map<string, Recorded>();
  /** The size of a folder is that of now, without what came since and with what has gone since. */
  function correct(path: string, by: number) {
    for (let at = parentOf(path, root); at !== null; at = parentOf(at, root)) {
      const folder = found.get(at);
      if (folder) folder.bytes += by;
    }
  }
  for (const entry of entries) {
    const { kind, allocatedBytes, boundary, countedElsewhere } = entry.item;
    if (boundary !== null || countedElsewhere) continue;
    if (kind !== "directory" && kind !== "file") continue;
    const path = pathOf(entry);
    const isFolder = kind === "directory";
    found.set(path, { path, parent: parentOf(path, root), bytes: allocatedBytes, isFolder });
  }
  for (const [path, sizeAt] of Object.entries(GROWN)) {
    const file = found.get(path);
    if (!file) continue;
    const before = Math.round(sizeAt(file.bytes, days) / 4096) * 4096;
    correct(path, before - file.bytes);
    file.bytes = before;
  }
  for (const { path, bytes, until } of GONE) {
    if (days < until || !found.has(parentOf(path, root) ?? "")) continue;
    const size = Math.round(bytes / 4096) * 4096;
    found.set(path, { path, parent: parentOf(path, root), bytes: size, isFolder: false });
    correct(path, size);
  }
  for (const [path, { bytes, isFolder }] of found) {
    if (path !== root && bytes < (isFolder ? FOLDER_BYTES : FILE_BYTES)) found.delete(path);
  }
  return found;
}

/** The earlier scans of the invented disk, and what they say about its present state. */
export class InventedHistory {
  #snapshots: { snapshot: Snapshot; days: number }[];
  readonly #entries: Entry[];
  #lastId: number;

  constructor(entries: Entry[], { earlier = DAYS_AGO.length } = {}) {
    this.#entries = entries;
    this.#snapshots = DAYS_AGO.slice(DAYS_AGO.length - earlier).map((days, index) => ({
      snapshot: this.#describe(index + 1, days),
      days,
    }));
    this.#lastId = this.#snapshots.length;
    const oldest = this.#snapshots[0];
    if (oldest) oldest.snapshot.pinned = true;
  }

  #describe(id: number, days: number): Snapshot {
    const root = this.#entries[0];
    if (!root) throw new Error("the disk has no entries");
    const allocatedBytes = recordedAt(this.#entries, days).get(pathOf(root))?.bytes ?? 0;
    const totalBytes = 256 * GIB;
    const reservedBytes = 12 * GIB;
    const usedBytes = allocatedBytes + 3 * GIB;
    const availableBytes = totalBytes - reservedBytes - usedBytes;
    return {
      id,
      root: pathOf(root),
      takenAt: NOW - days * DAY,
      allocatedBytes,
      fileCount: root.item.fileCount - 20 * days,
      directoryCount: 1200 - days,
      unreadableCount: 1,
      volume: { totalBytes, usedBytes, availableBytes, reservedBytes },
      pinned: false,
    };
  }

  /** Saves the present state and returns its id. */
  save(): number {
    this.#lastId += 1;
    this.#snapshots.push({ snapshot: this.#describe(this.#lastId, 0), days: 0 });
    return this.#lastId;
  }

  /** Newest first. */
  list(): Snapshot[] {
    return this.#snapshots.map(({ snapshot }) => ({ ...snapshot })).reverse();
  }

  has(id: number): boolean {
    return this.#snapshots.some(({ snapshot }) => snapshot.id === id);
  }

  pin(id: number, pinned: boolean) {
    for (const { snapshot } of this.#snapshots) if (snapshot.id === id) snapshot.pinned = pinned;
  }

  remove(id: number) {
    this.#snapshots = this.#snapshots.filter(({ snapshot }) => snapshot.id !== id);
  }

  #find(id: number) {
    const found = this.#snapshots.find(({ snapshot }) => snapshot.id === id);
    if (!found) throw new Error(`there is no earlier scan ${String(id)}`);
    return found;
  }

  /** How each entry has changed since a snapshot, by its id. `null` for what has no size. */
  since(id: number): (entry: Entry) => Change | null {
    const before = recordedAt(this.#entries, this.#find(id).days);
    return (entry) => {
      const { kind, allocatedBytes, boundary, countedElsewhere, complete } = entry.item;
      if (boundary !== null || countedElsewhere) return null;
      const known = before.get(pathOf(entry));
      if (known) return { type: "known", bytes: allocatedBytes - known.bytes, exact: complete };
      const least = kind === "directory" ? FOLDER_BYTES : FILE_BYTES;
      return { type: allocatedBytes >= least ? "new" : "small" };
    };
  }

  compare(a: number, b: number): ComparisonReport {
    const [before, after] = [this.#find(a), this.#find(b)].sort(
      (left, right) => left.snapshot.takenAt - right.snapshot.takenAt,
    );
    if (!before || !after) throw new Error("two snapshots are needed");
    const comparison = compareRecorded(
      before.snapshot,
      after.snapshot,
      recordedAt(this.#entries, before.days),
      recordedAt(this.#entries, after.days),
      MOVED.filter(({ at }) => before.days >= at && after.days < at),
    );
    const places = new Map<string, Place>(
      this.#entries.map((entry) => [
        pathOf(entry),
        { id: entry.item.id, directory: entry.parent?.item.id ?? entry.item.id },
      ]),
    );
    const placesOf = (paths: string[]) => paths.map((path) => places.get(path) ?? null);
    return {
      ...comparison,
      grownPlaces: placesOf(comparison.grown.map(({ path }) => path)),
      shrunkPlaces: placesOf(comparison.shrunk.map(({ path }) => path)),
      newPlaces: placesOf(comparison.newFiles.files.map(({ path }) => path)),
      movedPlaces: placesOf(comparison.movedFiles.map(({ to }) => to)),
      logPlaces: placesOf(comparison.growingLogs.map(({ path }) => path)),
    };
  }
}

function compareRecorded(
  before: Snapshot,
  after: Snapshot,
  old: Map<string, Recorded>,
  now: Map<string, Recorded>,
  moved: { from: string; to: string }[],
): Comparison {
  // Every path of both, a folder before what is in it.
  const paths = [...new Set([...old.keys(), ...now.keys()])].sort(
    (a, b) =>
      Number(a.startsWith("/")) - Number(b.startsWith("/")) || (a < b ? -1 : a === b ? 0 : 1),
  );
  const either = (path: string) => now.get(path) ?? old.get(path);
  const change = (path: string) => (now.get(path)?.bytes ?? 0) - (old.get(path)?.bytes ?? 0);

  const own = new Map(paths.map((path) => [path, change(path)]));
  for (const path of paths) {
    const parent = either(path)?.parent;
    if (parent != null) own.set(parent, (own.get(parent) ?? 0) - change(path));
  }
  // A moved file is neither growth nor loss.
  for (const { from, to } of moved) own.set(from, 0).set(to, 0);
  function sums(sign: 1 | -1): Map<string, number> {
    const sum = new Map<string, number>();
    for (const path of paths.toReversed()) {
      const all = (sum.get(path) ?? 0) + Math.max(0, sign * (own.get(path) ?? 0));
      sum.set(path, all);
      const parent = either(path)?.parent;
      if (parent != null) sum.set(parent, (sum.get(parent) ?? 0) + all);
    }
    return sum;
  }
  const [grown, shrunk] = [sums(1), sums(-1)];
  const root = paths[0] ?? "";

  function explain(sum: Map<string, number>): Growth[] {
    const least = Math.max(1, (sum.get(root) ?? 0) / 10);
    const found: Growth[] = [];
    function look(path: string) {
      const all = sum.get(path) ?? 0;
      if (all === 0) return;
      const heavy = paths.filter(
        (child) => either(child)?.parent === path && (sum.get(child) ?? 0) >= least,
      );
      const explained = heavy.reduce((total, child) => total + (sum.get(child) ?? 0), 0);
      const isRest = explained >= 0.8 * all;
      if (!isRest || all - explained >= least) {
        found.push({
          path,
          kind: either(path)?.isFolder ? "directory" : "file",
          bytes: isRest ? all - explained : all,
          beforeBytes: old.get(path)?.bytes ?? null,
          afterBytes: now.get(path)?.bytes ?? null,
          isRest,
          exact: path !== root,
        });
      }
      if (isRest) heavy.forEach(look);
    }
    look(root);
    return found.sort((a, b) => b.bytes - a.bytes).slice(0, 10);
  }

  function files(from: Map<string, Recorded>, other: Map<string, Recorded>, but: string[]) {
    const found: FileChange[] = [...from.values()]
      .filter(({ path, isFolder }) => !isFolder && !other.has(path) && !but.includes(path))
      .map(({ path, bytes }) => ({ path, allocatedBytes: bytes, modified: after.takenAt - DAY }))
      .sort((a, b) => b.allocatedBytes - a.allocatedBytes);
    const allocatedBytes = found.reduce((sum, file) => sum + file.allocatedBytes, 0);
    return { count: found.length, allocatedBytes, files: found } satisfies FileChanges;
  }

  const days = Math.max(1, (after.takenAt - before.takenAt) / DAY);
  return {
    before,
    after,
    grownBytes: grown.get(root) ?? 0,
    shrunkBytes: shrunk.get(root) ?? 0,
    grown: explain(grown),
    shrunk: explain(shrunk),
    newFiles: files(
      now,
      old,
      moved.map(({ to }) => to),
    ),
    deletedFiles: files(
      old,
      now,
      moved.map(({ from }) => from),
    ),
    movedFiles: moved.map(({ from, to }) => ({
      from,
      to,
      allocatedBytes: now.get(to)?.bytes ?? 0,
    })),
    movedCount: moved.length,
    growingLogs: [...now.values()]
      .filter(({ path }) => path.endsWith(".log") && change(path) > 0)
      .map(({ path, bytes }) => ({
        path,
        beforeBytes: old.get(path)?.bytes ?? null,
        afterBytes: bytes,
        bytesPerDay: Math.round(change(path) / days),
      })),
  };
}
