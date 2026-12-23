import type { DuplicateFile, DuplicateGroup, DuplicateReport, Reclaimable } from "@/bindings";
import { analysisOf } from "./analysis";
import { pathOf, type Entry } from "./disk";

/** The smallest limit for the length of files, and the most files of a group that are listed. */
const SMALLEST_LIMIT = 64 * 1024;
const LISTED_FILES = 100;

/**
 * The files of the invented disk that have the same content, by the same rules as `reclaimfs-core`.
 * Folders of programs are left out: hidden ones, and those that the analysis recognises.
 */
export function duplicatesOf(
  entries: Entry[],
  keep: string[],
  { minBytes, offset, limit }: { minBytes: number; offset: number; limit: number },
): DuplicateReport {
  const least = Math.max(minBytes, SMALLEST_LIMIT);
  const recognised = new Set(analysisOf(entries, []).analysis.findings.map(({ id }) => id));
  const managed = ({ item, parent }: Entry) =>
    parent !== null &&
    item.kind === "directory" &&
    (recognised.has(item.id) || item.name.startsWith("."));
  const around = (entry: Entry): Entry[] =>
    entry.parent ? [entry.parent, ...around(entry.parent)] : [];

  const byContent = new Map<string, Entry[]>();
  for (const entry of entries) {
    const { item, content } = entry;
    if (content === null || item.countedElsewhere || item.apparentBytes < least) continue;
    if (around(entry).some(managed)) continue;
    byContent.set(content, [...(byContent.get(content) ?? []), entry]);
  }
  const groups = [...byContent.values()]
    .filter((files) => files.length > 1)
    .map((files) => describe(entries, files, keep))
    .sort(
      (a, b) =>
        certain(b.reclaimable) - certain(a.reclaimable) || b.apparentBytes - a.apparentBytes,
    );

  return {
    minBytes: least,
    groupCount: groups.length,
    fileCount: groups.reduce((sum, group) => sum + group.fileCount, 0),
    reclaimable: {
      type: groups.every(({ reclaimable }) => reclaimable.type === "exact") ? "exact" : "atLeast",
      bytes: groups.reduce((sum, { reclaimable }) => sum + certain(reclaimable), 0),
    },
    groups: groups.slice(offset, offset + limit),
    leftOutBytes: entries
      .filter((entry) => managed(entry) && !around(entry).some(managed))
      .reduce((sum, { item }) => sum + item.allocatedBytes, 0),
    unreadableCount: 0,
    changedCount: 0,
    readBytes: groups.reduce((sum, group) => sum + group.apparentBytes * group.fileCount, 0),
    elapsedMs: 1200,
    storeProblem: null,
  };
}

function certain(amount: Reclaimable): number {
  return amount.type === "unknown" ? 0 : amount.bytes;
}

function describe(entries: Entry[], copies: Entry[], keep: string[]): DuplicateGroup {
  const files = copies
    .map((copy): DuplicateFile => {
      const path = pathOf(copy);
      const names = entries
        .filter((other) => other.content === copy.content && other.item.countedElsewhere)
        // The invented disk has one file with several names, and they are in one folder.
        .filter((other) => copy.item.hardLinked && other.parent === copy.parent)
        .map(pathOf);
      const isKept = [path, ...names].some((name) =>
        keep.some((folder) => name === folder || name.startsWith(`${folder}/`)),
      );
      return {
        id: copy.item.id,
        directory: copy.parent?.item.id ?? 0,
        path,
        allocatedBytes: copy.item.allocatedBytes,
        modified: copy.item.modified,
        otherNames: names,
        otherNameCount: names.length,
        outsideNameCount: 0,
        sharesSpace: false,
        protected: isKept ? "kept" : null,
      };
    })
    .sort((a, b) => (a.path < b.path ? -1 : 1));

  // All copies on the invented disk use the same space, so it does not matter which one stays.
  const each = copies[0]?.item.allocatedBytes ?? 0;
  const removable = files.filter((file) => file.protected === null).length;
  const removed = removable === files.length ? removable - 1 : removable;
  return {
    apparentBytes: copies[0]?.item.apparentBytes ?? 0,
    reclaimable: { type: "exact", bytes: removed * each },
    fileCount: files.length,
    files: files.slice(0, LISTED_FILES),
  };
}
