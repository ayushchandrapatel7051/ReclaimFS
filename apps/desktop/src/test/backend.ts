import { mockIPC } from "@tauri-apps/api/mocks";
import type {
  BrowseEntry,
  Change,
  Choice,
  CleanupEvent,
  CommandError,
  DirectoryPage,
  DuplicateEvent,
  History,
  ItemId,
  LargeFiles,
  NodeId,
  ScanEvent,
  ScannedFolder,
  ScanReport,
  SearchStep,
  SettingsReport,
  SnapshotId,
  Sort,
  Tile,
  Volume,
} from "@/bindings";
import { analysisOf } from "./analysis";
import { InventedCleanup } from "./cleanup";
import {
  DAY,
  file,
  folder,
  holding,
  mountPoint,
  GIB,
  inventedDisk,
  NOW,
  pathOf,
  scanned,
  type Draft,
  type Entry,
} from "./disk";
import { duplicatesOf } from "./duplicates";
import { InventedHistory } from "./history";

/**
 * A stand-in for the Rust side, so that the UI runs in a browser and in tests. It answers every command
 * with the figures of an invented disk, by the same rules as `reclaimfs-core`.
 */
export interface BackendOptions {
  disk?: Draft;
  /** What `list_volumes` answers. */
  volumes?: Volume[] | CommandError;
  /** How long a scan takes, in milliseconds. */
  scanMs?: number;
  /** How long a search for duplicates takes, in milliseconds. */
  searchMs?: number;
  /** How long every other answer takes, in milliseconds. */
  latencyMs?: number;
  /** What the user left out of scans and wants to keep. The scans of the invented disk ignore it. */
  settings?: Pick<SettingsReport, "exclude" | "keep"> & { snapshots?: boolean };
  /** How many earlier scans of the disk there are, at most 12. */
  earlier?: number;
  /** The folders scanned before. Without them it is the disk, if it has an earlier scan. */
  scanned?: ScannedFolder[];
  /** Why the result of a scan could not be saved. */
  problem?: string | null;
  /** The folder that is chosen to be left out. `null` closes the dialog. */
  excludedFolder?: string | null;
  /** How long a cleanup takes, in milliseconds. */
  cleanupMs?: number;
  /** Paths that a cleanup finds changed since its preview. */
  changed?: string[];
  /** How many things were cleaned up before. */
  cleaned?: number;
  /** Commands that reject every call, each with its error. */
  failing?: Partial<Record<string, CommandError>>;
}

/** What a command rejects with. */
class Rejection extends Error {
  readonly code: CommandError["code"];

  constructor({ code, message }: CommandError) {
    super(message);
    this.code = code;
  }
}

/** The most tiles of a map, and the share of the map below which a tile is not worth drawing. */
const MAX_TILES = 2000;
const SMALLEST_SHARE = 1 / 20_000;

const capacity = (total: number, used: number, reserved: number) => ({
  totalBytes: total * GIB,
  usedBytes: used * GIB,
  availableBytes: (total - used - reserved) * GIB,
  reservedBytes: reserved * GIB,
});

const missingBytes = 3 * GIB;
const defaultVolumes = (allocatedBytes: number): Volume[] => [
  {
    mountPoint: "/",
    device: "/dev/sda2",
    fileSystem: "ext4",
    readOnly: false,
    capacity: capacity(120, 97, 6),
    problem: null,
  },
  {
    mountPoint: "/data",
    device: "/dev/sda3",
    fileSystem: "ext4",
    readOnly: false,
    capacity: capacity(256, (allocatedBytes + missingBytes) / GIB, 12),
    problem: null,
  },
  {
    mountPoint: "/data/usb-drive",
    device: "/dev/sdc1",
    fileSystem: "exfat",
    readOnly: true,
    capacity: null,
    problem: "Permission denied (os error 13)",
  },
];

const before = (
  id: number,
  path: string,
  days: number,
  gib: number,
  unreadableCount = 0,
): ScannedFolder => ({
  root: { id, path },
  snapshot: {
    id,
    root: path,
    takenAt: NOW - days * DAY,
    allocatedBytes: gib * GIB,
    fileCount: 1000,
    directoryCount: 100,
    unreadableCount,
    volume: null,
    pinned: false,
  },
});

/** Several folders that were scanned before, the last one first. */
export const SCANNED: ScannedFolder[] = [
  before(1, "/data", 1, 58),
  before(2, "/home/user/projects/web-app", 3, 4.5, 2),
  before(3, "/data/ml-lab", 8, 31),
  before(4, "/data/backups/archive/2026/machines/build-server/cli-tool", 20, 12),
  before(5, "/home/user", 45, 97),
  before(6, "/data/photos", 90, 7),
];

export function installBackend({
  disk = inventedDisk(),
  volumes: suppliedVolumes,
  scanMs = 0,
  searchMs = 0,
  latencyMs = 0,
  settings: { exclude, keep, snapshots = true } = {
    exclude: ["/data/backups/old", "*.iso"],
    keep: [],
  },
  earlier = 12,
  scanned: scannedBefore,
  problem = null,
  excludedFolder = "/data/photos",
  cleanupMs = 0,
  changed = [],
  cleaned = 0,
  failing = {},
}: BackendOptions = {}): void {
  const entries = scanned(disk);
  const root = entries[0];
  if (!root) throw new Error("the disk has no entries");
  const volumes = suppliedVolumes ?? defaultVolumes(root.item.allocatedBytes);
  const drives = Array.isArray(volumes)
    ? volumes.map((volume, index) => ({
        ...volume,
        diskMountPoint: volume.mountPoint,
        disk: !suppliedVolumes && index < 2 ? { id: 2000, path: "sda" } : null,
        mountId: index + 1,
        root: { id: 1000 + index, path: volume.mountPoint },
      }))
    : [];
  const systemDisk = folder("/", [
    folder("usr", [file("tool", 16 * GIB)]),
    folder("var", [file("packages", 8 * GIB)]),
    mountPoint("data", { device: "/dev/sda3", fileSystem: "ext4" }),
    mountPoint("proc", { device: "proc", fileSystem: "proc" }),
    holding("embedder", file("spare.bin", 1.2 * GIB)),
  ]);
  const system = scanned(systemDisk);
  for (const { item } of system) {
    if (item.mounted) item.mountId = item.name === "data" ? 2 : 11;
  }
  let active = entries;
  const folderHistory = new InventedHistory(entries, { earlier });
  let history = folderHistory;
  let diskHistory: InventedHistory | null = null;
  const cleanup = new InventedCleanup(entries, { runMs: cleanupMs, changed, earlier: cleaned });
  /** The snapshot of the finished scan. */
  let current: SnapshotId | null = null;
  const running = new Map<number, () => void>();
  let lastScanId = 0;
  let finishedId: number | null = null;
  /** The limit of the last search for duplicates in the finished scan. */
  let searchedFrom: number | null = null;
  let stopSearch: (() => void) | null = null;

  const settings = (): SettingsReport => ({
    file: "/home/user/.config/reclaimfs/config.toml",
    portableFolder: null,
    exclude: [...exclude],
    keep: [...keep],
    snapshots,
  });
  const enter = (list: string[], entry: string) => (list.includes(entry) ? list : [...list, entry]);

  /** The folder with this id, or the error that Rust would return. */
  function directory(scanId: unknown, id: unknown): Entry {
    if (scanId !== finishedId) {
      throw new Rejection({ code: "unknown_scan", message: "this scan is no longer in memory" });
    }
    const entry = active[id as NodeId];
    if (entry?.item.kind !== "directory") {
      throw new Rejection({ code: "unknown_directory", message: "this folder is not in the scan" });
    }
    return entry;
  }

  function historyOf(scanId: unknown): History {
    directory(scanId, 0);
    return { enabled: snapshots, current, snapshots: history.list(), problem };
  }

  /** The id of a snapshot, or the error that Rust would return. */
  function known(id: unknown): SnapshotId {
    if (!history.has(id as SnapshotId)) {
      throw new Rejection({
        code: "unknown_snapshot",
        message: `there is no earlier scan ${String(id)}`,
      });
    }
    return id as SnapshotId;
  }

  /** How entries have changed since the snapshot with this id. Without one, nothing is said. */
  function changes(since: unknown): (entry: Entry) => Change | null {
    return since == null ? () => null : history.since(known(since));
  }

  function startScan(rootId: unknown, send: (event: ScanEvent) => void): number {
    const scanId = ++lastScanId;
    const steps = scanMs > 0 ? Math.max(1, Math.round(scanMs / 100)) : 1;
    let step = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    function next() {
      if (step === steps) {
        running.delete(scanId);
        finishedId = scanId;
        stopSearch?.();
        searchedFrom = null;
        if (rootId === 2000) {
          active = scanned(folder("Entire disk · sda", [systemDisk, disk], { allocatedBytes: 0 }));
          for (const { item } of active) {
            if (item.mounted) item.mountId = item.name === "data" ? 2 : 11;
          }
          diskHistory ??= new InventedHistory(active, { earlier });
          history = diskHistory;
          current = snapshots && problem === null ? history.save() : null;
          const partitions =
            active[0]?.children.map((entry, index) => ({
              status: "measured" as const,
              mountId: index + 1,
              nodeId: entry.item.id,
              report: report([entry, ...below(entry)], scanMs),
            })) ?? [];
          const summary = report(active, scanMs);
          summary.directoryCount -= 1;
          summary.volume = null;
          send({ type: "diskFinished", report: { scanId, summary, partitions } });
          return;
        }
        active = rootId === 1000 ? system : entries;
        history = folderHistory;
        current = snapshots && problem === null ? history.save() : null;
        send({ type: "finished", scanId, report: report(active, scanMs) });
        return;
      }
      const at = entries[Math.floor((entries.length - 1) * (step / steps))];
      send({
        type: "progress",
        entries: Math.ceil(entries.length * (step / steps)) || 1,
        allocatedBytes: Math.round(((root?.item.allocatedBytes ?? 0) * step) / steps),
        currentDirectory: at ? pathOf(at.parent ?? at) : "",
        fraction: step / steps,
      });
      step += 1;
      timer = setTimeout(next, scanMs / steps);
    }
    running.set(scanId, () => {
      clearTimeout(timer);
      running.delete(scanId);
      send({ type: "cancelled" });
    });
    timer = setTimeout(next, 0);
    return scanId;
  }

  /**
   * Prepares without a word, then compares the files, which is quick, and then reads them. A newer
   * search stops an older one.
   */
  function startSearch(minBytes: number, send: (event: DuplicateEvent) => void) {
    stopSearch?.();
    const { fileCount, readBytes } = duplicatesOf(active, keep, { minBytes, offset: 0, limit: 0 });
    const total = { totalFiles: fileCount, totalBytes: readBytes };
    const steps = searchMs > 0 ? Math.max(1, Math.round(searchMs / 100)) : 1;
    const preparing = Math.floor(steps / 5);
    const comparing = Math.floor(steps / 5);
    let step = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    function progress(name: SearchStep, share: number) {
      const doneFiles = Math.floor(fileCount * share);
      const doneBytes = Math.floor(readBytes * share);
      send({ type: "progress", step: name, doneFiles, doneBytes, ...total });
    }
    function next() {
      if (step === steps) {
        stopSearch = null;
        searchedFrom = minBytes;
        send({ type: "finished" });
        return;
      }
      const reading = step - preparing - comparing;
      if (reading >= 0) progress("reading", reading / (steps - preparing - comparing));
      else if (step >= preparing) progress("comparing", (step - preparing) / comparing);
      step += 1;
      timer = setTimeout(next, searchMs / steps);
    }
    stopSearch = () => {
      clearTimeout(timer);
      stopSearch = null;
      send({ type: "cancelled" });
    };
    timer = setTimeout(next, 0);
  }

  function answer(command: string, args: Record<string, unknown>): unknown {
    const failure = failing[command];
    if (failure) throw new Rejection(failure);
    switch (command) {
      case "list_volumes":
        if (!Array.isArray(volumes)) throw new Rejection(volumes);
        return drives;
      case "browse_volume": {
        const drive = drives.find((one) => one.root.id === args.rootId);
        if (!drive || drive.problem)
          throw new Rejection({
            code: "root_unavailable",
            message: drive?.problem ?? "No such volume",
          });
        return {
          id: args.directory,
          shortcuts: root?.children
            .filter(
              ({ item, unreadable }) =>
                item.kind === "directory" &&
                !item.boundary &&
                !unreadable &&
                !item.name.startsWith("."),
            )
            .toSorted(byName)
            .slice(0, 10)
            .map(({ item }) => ({ id: item.id, name: item.name })),
        };
      }
      case "close_listing":
        return null;
      case "browse_page": {
        const matches =
          entries[args.listing as number]?.children
            .filter(
              ({ item }) =>
                (args.hidden === true || !item.name.startsWith(".")) &&
                item.name.toLowerCase().includes((args.filter as string).toLowerCase()),
            )
            .toSorted(byName) ?? [];
        const offset = args.offset as number;
        return {
          total: matches.length,
          entries: matches.slice(offset, offset + 100).map(({ item, unreadable }): BrowseEntry => ({
            id: item.id,
            name: item.name,
            kind: item.kind,
            modified: item.modified,
            mountId: item.mounted
              ? (drives.find((one) => one.device === item.mounted?.device)?.mountId ?? -1)
              : null,
            accessible: item.kind === "directory" && !item.boundary && !unreadable,
          })),
        };
      }
      case "pick_root":
        return { id: 0, path: root?.item.name };
      case "start_scan": {
        const channel = args.onEvent as { onmessage: (event: ScanEvent) => void };
        return startScan(args.rootId, (event) => {
          channel.onmessage(event);
        });
      }
      case "cancel_scan":
        running.get(args.scanId as number)?.();
        return null;
      case "get_children":
        return page(
          directory(args.scanId, args.directory),
          args.sort as Sort,
          changes(args.since),
          args.offset as number,
          args.limit as number,
        );
      case "find_child": {
        const { children } = directory(args.scanId, args.directory);
        const sorted = children.toSorted(inOrder(args.sort as Sort, changes(args.since)));
        const position = sorted.findIndex(({ item }) => item.id === args.child);
        return position === -1 ? null : position;
      }
      case "get_treemap":
        return treemap(directory(args.scanId, args.directory), changes(args.since));
      case "list_large_files":
        directory(args.scanId, 0);
        return largeFiles(active, args.minBytes as number, args.limit as number);
      case "get_analysis":
        directory(args.scanId, 0);
        return analysisOf(active, keep);
      case "find_duplicates": {
        directory(args.scanId, 0);
        const channel = args.onEvent as { onmessage: (event: DuplicateEvent) => void };
        startSearch(args.minBytes as number, (event) => {
          channel.onmessage(event);
        });
        return null;
      }
      case "cancel_duplicates":
        if (args.scanId === finishedId) stopSearch?.();
        return null;
      case "list_duplicate_groups":
        directory(args.scanId, 0);
        if (searchedFrom === null) return null;
        return duplicatesOf(active, keep, {
          minBytes: searchedFrom,
          offset: args.offset as number,
          limit: args.limit as number,
        });
      case "get_history":
        return historyOf(args.scanId);
      case "compare_snapshots":
        directory(args.scanId, 0);
        return history.compare(known(args.a), known(args.b));
      case "pin_snapshot":
        history.pin(known(args.snapshot), args.pinned as boolean);
        return historyOf(args.scanId);
      case "remove_snapshot":
        history.remove(known(args.snapshot));
        if (current === args.snapshot) current = null;
        return historyOf(args.scanId);
      case "list_scanned_folders": {
        if (scannedBefore) return scannedBefore;
        const [snapshot] = history.list();
        return snapshot ? [{ root: { id: 0, path: snapshot.root }, snapshot }] : [];
      }
      case "save_snapshots":
        snapshots = args.enabled as boolean;
        return settings();
      case "get_settings":
        return settings();
      case "exclude_folder":
        if (excludedFolder === null) return null;
        exclude = enter(exclude, excludedFolder);
        return settings();
      case "exclude_name": {
        const pattern = args.pattern as string;
        const reason = patternError(pattern);
        if (reason !== null) {
          const message = `this name cannot be left out of scans: ${reason}`;
          throw new Rejection({ code: "invalid_entry", message });
        }
        exclude = enter(exclude, pattern);
        return settings();
      }
      case "stop_excluding":
        exclude = exclude.filter((entry) => entry !== args.entry);
        return settings();
      case "keep_folder":
        keep = enter(keep, pathOf(directory(args.scanId, args.directory)));
        return settings();
      case "stop_keeping":
        keep = keep.filter((entry) => entry !== args.entry);
        return settings();
      case "preview_cleanup":
        directory(args.scanId, 0);
        return cleanup.previewCleanup(args.choices as Choice[], keep);
      case "preview_restore":
        return cleanup.previewRestore(args.items as ItemId[]);
      case "preview_purge":
        return cleanup.previewPurge(args.items as ItemId[]);
      case "run_cleanup": {
        const channel = args.onEvent as { onmessage: (event: CleanupEvent) => void };
        const started = cleanup.run(args.code as string, (event) => {
          channel.onmessage(event);
        });
        if (started) return null;
        const message = "this preview is no longer valid. Make a new one";
        throw new Rejection({ code: "preview_outdated", message });
      }
      case "cancel_cleanup":
        cleanup.cancel();
        return null;
      case "get_cleanup_history":
        return cleanup.history();
      default:
        throw new Error(`unexpected command ${command}`);
    }
  }

  mockIPC(async (command, payload) => {
    if (latencyMs > 0) await new Promise((resolve) => setTimeout(resolve, latencyMs));
    return answer(command, payload as Record<string, unknown>);
  });
}

/** Why a name cannot be left out of scans. */
function patternError(pattern: string): string | null {
  if (pattern === "") return "the name is empty";
  if (pattern.includes("/")) return "a name cannot contain a slash";
  return pattern.includes("*") && /^[*?]+$/.test(pattern) ? "it matches every name" : null;
}

/** Largest first, then by name. */
function bySize(a: Entry, b: Entry): number {
  return b.item.allocatedBytes - a.item.allocatedBytes || byName(a, b);
}

function byName(a: Entry, b: Entry): number {
  const [left, right] = [a.item.name.toLowerCase(), b.item.name.toLowerCase()];
  return left < right ? -1 : Number(left > right);
}

/** Entries that were not measured come last, whatever the direction. */
function inOrder(
  { key, descending }: Sort,
  changeOf: (entry: Entry) => Change | null,
): (a: Entry, b: Entry) => number {
  const direction = descending ? -1 : 1;
  const unmeasured = ({ item }: Entry) => Number(item.boundary !== null);
  const field = { size: "allocatedBytes", files: "fileCount", modified: "modified" } as const;
  if (key === "name") return (a, b) => direction * byName(a, b);
  if (key === "change") {
    const grown = (entry: Entry) => {
      const change = changeOf(entry);
      if (change?.type === "known") return change.bytes;
      return change?.type === "new" ? entry.item.allocatedBytes : null;
    };
    return (a, b) => {
      const [left, right] = [grown(a), grown(b)];
      const unknown = Number(left === null) - Number(right === null);
      return unknown || direction * ((left ?? 0) - (right ?? 0)) || byName(a, b);
    };
  }
  const by = field[key];
  return (a, b) =>
    (key === "modified" ? 0 : unmeasured(a) - unmeasured(b)) ||
    direction * (a.item[by] - b.item[by]) ||
    byName(a, b);
}

function page(
  directory: Entry,
  sort: Sort,
  changeOf: (entry: Entry) => Change | null,
  offset: number,
  limit: number,
): DirectoryPage {
  const item = (entry: Entry) => ({ ...entry.item, change: changeOf(entry) });
  const ancestors = [];
  for (let at = directory.parent; at; at = at.parent) {
    ancestors.unshift({ id: at.item.id, name: at.item.name });
  }
  const sorted = directory.children.toSorted(inOrder(sort, changeOf));
  return {
    directory: item(directory),
    ancestors,
    total: sorted.length,
    offset,
    items: sorted.slice(offset, offset + limit).map(item),
  };
}

function below(directory: Entry): Entry[] {
  return directory.children.flatMap((child) => [child, ...below(child)]);
}

/** The largest entries at any depth, and for every folder one tile for the rest. */
function treemap(
  directory: Entry,
  changeOf: (entry: Entry) => Change | null,
  limit = MAX_TILES,
): Tile[] {
  const smallest = directory.item.allocatedBytes * SMALLEST_SHARE;
  const candidates = below(directory)
    .filter(({ item }) => item.allocatedBytes > smallest)
    // A folder is never smaller than what is in it. Its lower id puts it first when they are equal.
    .sort((a, b) => b.item.allocatedBytes - a.item.allocatedBytes || a.item.id - b.item.id);

  for (let shown = Math.min(candidates.length, limit - 1); ; shown = Math.max(0, shown - 100)) {
    const tiles = tilesFor([directory, ...candidates.slice(0, shown)], changeOf);
    if (tiles.length <= limit) return tiles;
  }
}

function tilesFor(shown: Entry[], changeOf: (entry: Entry) => Change | null): Tile[] {
  const position = new Map(shown.map((entry, index) => [entry, index]));
  const tiles: Tile[] = shown.map((entry, index) => ({
    type: "item",
    parent: index === 0 || !entry.parent ? null : (position.get(entry.parent) ?? null),
    id: entry.item.id,
    name: entry.item.name,
    kind: entry.item.kind,
    allocatedBytes: entry.item.allocatedBytes,
    fileCount: entry.item.fileCount,
    complete: entry.item.complete,
    change: changeOf(entry),
  }));
  shown.forEach((entry, parent) => {
    const rest = entry.children.filter(
      (child) => child.item.allocatedBytes > 0 && !position.has(child),
    );
    if (rest.length === 0) return;
    const allocatedBytes = rest.reduce((sum, child) => sum + child.item.allocatedBytes, 0);
    tiles.push({ type: "smaller", parent, count: rest.length, allocatedBytes });
  });
  return tiles;
}

function largeFiles(entries: Entry[], minBytes: number, limit: number): LargeFiles {
  const found = entries
    .filter(({ item }) => item.kind === "file" && !item.countedElsewhere)
    .filter(({ item }) => item.allocatedBytes >= minBytes)
    .sort(bySize);
  return {
    count: found.length,
    allocatedBytes: found.reduce((sum, { item }) => sum + item.allocatedBytes, 0),
    files: found.slice(0, limit).map((entry) => ({
      id: entry.item.id,
      directory: entry.parent?.item.id ?? 0,
      path: pathOf(entry),
      allocatedBytes: entry.item.allocatedBytes,
      apparentBytes: entry.item.apparentBytes,
      modified: entry.item.modified,
      hardLinked: entry.item.hardLinked,
    })),
  };
}

function report(entries: Entry[], elapsedMs: number): ScanReport {
  const [root] = entries;
  if (!root) throw new Error("the disk has no entries");
  const unreadable = entries.flatMap((entry) =>
    entry.unreadable === null ? [] : [{ path: pathOf(entry), reason: entry.unreadable }],
  );
  return {
    root: root.item.name,
    allocatedBytes: root.item.allocatedBytes,
    apparentBytes: root.item.apparentBytes,
    fileCount: root.item.fileCount,
    directoryCount: entries.filter(
      ({ item }) => item.kind === "directory" && item.boundary === null,
    ).length,
    complete: root.item.complete,
    unreadableCount: unreadable.length,
    unreadable,
    excludedCount: 0,
    volume: { usedBytes: root.item.allocatedBytes + missingBytes, missingBytes },
    vanishedCount: 2,
    largest: root.children
      .toSorted(bySize)
      .slice(0, 10)
      .map(({ item }) => item),
    elapsedMs,
  };
}
