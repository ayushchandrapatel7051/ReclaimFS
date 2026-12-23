import type {
  Choice,
  CleanedItem,
  CleanupEvent,
  CleanupHistory,
  CleanupPreview,
  ItemId,
  ItemResult,
  LeftOut,
  PreviewItem,
  Reclaimable,
} from "@/bindings";
import { isInTrash } from "@/features/cleanup/history-words";
import { analysisOf } from "./analysis";
import { DAY, GIB, NOW, pathOf, type Entry } from "./disk";
import { duplicatesOf } from "./duplicates";

const nothing: Reclaimable = { type: "exact", bytes: 0 };
const TRASH = "/home/user/.local/share/Trash";
/** How long a preview can be approved, in seconds. */
const VALID_FOR = 15 * 60;

/** What was cleaned up on the invented disk before the app was opened. */
const EARLIER: CleanedItem[] = [
  {
    item: 3,
    path: "/data/old-shop/.cache",
    what: "Build cache",
    allocatedBytes: 2 * GIB,
    at: NOW - 2 * DAY,
    whereabouts: "inTrash",
    detail: null,
  },
  {
    item: 2,
    path: "/data/cli-tool/target",
    what: "Rust build output",
    allocatedBytes: 5 * GIB,
    at: NOW - 9 * DAY,
    whereabouts: "restored",
    detail: null,
  },
  {
    item: 1,
    path: "/data/web-app/dist",
    what: "Website build output",
    allocatedBytes: GIB / 4,
    at: NOW - 30 * DAY,
    whereabouts: "gone",
    detail: null,
  },
];

/** The last `count` cleanups. Beyond those above, more caches that are still in the trash. */
function earlierItems(count: number): CleanedItem[] {
  const more = Array.from({ length: Math.max(0, count - EARLIER.length) }, (_, index) => ({
    item: EARLIER.length + 1 + index,
    path: `/data/builds/job-${String(index + 1)}/.cache`,
    what: "Build cache",
    allocatedBytes: GIB / 1024,
    at: NOW - 40 * DAY,
    whereabouts: "inTrash" as const,
    detail: null,
  }));
  return [...more, ...EARLIER.slice(Math.max(0, EARLIER.length - count))];
}

/**
 * The cleanup of the invented disk, by the same rules as `reclaimfs-cleanup`: only the last preview can
 * be carried out, and only once. The disk itself does not change.
 */
export class InventedCleanup {
  private readonly entries: Entry[];
  private readonly runMs: number;
  /** Paths that turn out to have changed when it matters. */
  private readonly changed: ReadonlySet<string>;
  private items: CleanedItem[];
  private pending: CleanupPreview | null = null;
  private previews = 0;
  private cancelled = false;

  constructor(
    entries: Entry[],
    {
      runMs = 0,
      changed = [],
      earlier = 0,
    }: { runMs?: number; changed?: string[]; earlier?: number },
  ) {
    this.entries = entries;
    this.runMs = runMs;
    this.changed = new Set(changed);
    this.items = earlierItems(earlier);
  }

  previewCleanup(choices: Choice[], keep: string[]): CleanupPreview {
    const findings = analysisOf(this.entries, keep).analysis.findings;
    const { groups } = duplicatesOf(this.entries, keep, {
      minBytes: 0,
      offset: 0,
      limit: Number.MAX_SAFE_INTEGER,
    });
    const picked = new Set(choices.filter(({ type }) => type === "copy").map(({ id }) => id));
    const items: PreviewItem[] = [];
    const leftOut: LeftOut[] = [];
    for (const { type, id } of choices) {
      const entry = this.entries[id];
      if (!entry) continue;
      const path = pathOf(entry);
      const { allocatedBytes } = entry.item;
      const leave = (reason: string) => leftOut.push({ path, allocatedBytes, reasons: [reason] });
      if (type === "finding") {
        const finding = findings.find((known) => known.id === id);
        if (!finding) leave("It was not recognised as something that can be removed.");
        else if (finding.risk === "protected") {
          leftOut.push({ path, allocatedBytes, reasons: finding.reasons });
        } else {
          const { title: what, reclaimable, risk, reasons, evidence, restoration } = finding;
          items.push({
            ...{ item: null, path, what, goesTo: TRASH, stays: null, allocatedBytes },
            ...{ reclaimable, risk, reasons, evidence, restoration },
          });
        }
        continue;
      }
      const group = groups.find(({ files }) => files.some((file) => file.id === id));
      const file = group?.files.find((copy) => copy.id === id);
      const stays = group?.files.find((copy) => !picked.has(copy.id));
      if (!group || !file) leave("No other file with the same content is known.");
      else if (file.protected !== null) leave("You chose to keep what is in this folder.");
      else if (!stays) leave("One copy has to stay.");
      else {
        items.push({
          ...{ item: null, path, what: "Duplicate file", goesTo: TRASH, stays: stays.path },
          ...{ allocatedBytes, reclaimable: { type: "exact", bytes: allocatedBytes } },
          ...{ risk: "review", reasons: ["Only you know which copy you need."] },
          evidence: [`It has the same content as ${stays.path}.`],
          restoration: { command: null, downloads: false },
        });
      }
    }
    return this.wait("trash", items, leftOut);
  }

  previewRestore(ids: ItemId[]): CleanupPreview {
    return this.ofTrashed("restore", ids);
  }

  previewPurge(ids: ItemId[]): CleanupPreview {
    return this.ofTrashed("purge", ids);
  }

  private ofTrashed(action: "restore" | "purge", ids: ItemId[]): CleanupPreview {
    const items: PreviewItem[] = [];
    const leftOut: LeftOut[] = [];
    for (const known of this.items.filter(({ item }) => ids.includes(item))) {
      const { item, path, what, allocatedBytes } = known;
      if (!isInTrash(known)) {
        leftOut.push({ path, allocatedBytes, reasons: ["It is not in the trash any more."] });
        continue;
      }
      items.push({
        ...{ item, path, what, goesTo: action === "restore" ? path : null, stays: null },
        ...{ allocatedBytes, reclaimable: { type: "exact", bytes: allocatedBytes } },
        ...{ risk: "review", reasons: [], evidence: [] },
        restoration: { command: null, downloads: false },
      });
    }
    return this.wait(action, items, leftOut);
  }

  private wait(
    action: CleanupPreview["action"],
    items: PreviewItem[],
    leftOut: LeftOut[],
  ): CleanupPreview {
    const bytesOf = ({ reclaimable }: PreviewItem) =>
      reclaimable.type === "unknown" ? 0 : reclaimable.bytes;
    items.sort((a, b) => bytesOf(b) - bytesOf(a));
    const all: Reclaimable = {
      type: "exact",
      bytes: items.reduce((sum, item) => sum + bytesOf(item), 0),
    };
    this.pending = {
      action,
      code: `code${String(++this.previews)}`,
      items,
      leftOut,
      freedNow: action === "purge" ? all : nothing,
      freedAfterEmptying: action === "restore" ? nothing : all,
      expiresAt: Math.floor(Date.now() / 1000) + VALID_FOR,
    };
    return this.pending;
  }

  /** Returns `false`, and does nothing, if this is not the last preview or it was used. */
  run(code: string, send: (event: CleanupEvent) => void): boolean {
    const preview = this.pending;
    this.pending = null;
    if (preview?.code !== code) return false;
    this.cancelled = false;
    const { action, items } = preview;
    const total = items.length;
    const results: ItemResult[] = [];
    const next = () => {
      const item = items[results.length];
      if (!item) {
        send({ type: "progress", done: total, total, current: "" });
        const stopped = this.cancelled ? "It was cancelled." : null;
        const { freedNow } = preview;
        const measuredBytes = freedNow.type === "unknown" ? null : freedNow.bytes;
        const report = { action, items: results, stopped, expected: freedNow, measuredBytes };
        send({ type: "finished", report });
        return;
      }
      send({ type: "progress", done: results.length, total, current: item.path });
      setTimeout(() => {
        results.push(this.carryOut(action, item));
        next();
      }, this.runMs / total);
    };
    setTimeout(next, 0);
    return true;
  }

  private carryOut(action: CleanupPreview["action"], shown: PreviewItem): ItemResult {
    const { path, what, allocatedBytes } = shown;
    const item = shown.item ?? Math.max(0, ...this.items.map((known) => known.item)) + 1;
    const result = { item, path, what, allocatedBytes };
    if (this.cancelled) {
      return { ...result, state: "skipped", detail: "The cleanup stopped before it." };
    }
    if (this.changed.has(path)) {
      const detail = "It has changed since the preview.";
      if (action === "trash") {
        const at = Math.floor(Date.now() / 1000);
        this.items = [{ ...result, at, whereabouts: "notMoved", detail }, ...this.items];
      }
      return { ...result, state: "skipped", detail };
    }
    if (action === "trash") {
      const at = Math.floor(Date.now() / 1000);
      this.items = [{ ...result, at, whereabouts: "inTrash", detail: null }, ...this.items];
    } else {
      const whereabouts = action === "purge" ? "purged" : "restored";
      this.items = this.items.map((known) =>
        known.item === item ? { ...known, whereabouts } : known,
      );
    }
    return { ...result, state: "done", detail: null };
  }

  cancel(): void {
    this.cancelled = true;
  }

  history(): CleanupHistory {
    const inTrash = this.items.filter(isInTrash);
    return {
      items: [...this.items],
      inTrashBytes: inTrash.reduce((sum, { allocatedBytes }) => sum + allocatedBytes, 0),
    };
  }
}
