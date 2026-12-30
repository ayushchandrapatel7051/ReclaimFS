import type { EntryInfo, Item, Kind, Mounted, NodeId } from "@/bindings";

export const KIB = 1024;
export const MIB = 1024 * KIB;
export const GIB = 1024 * MIB;

/** The space that a directory itself takes. */
const DIRECTORY_BYTES = 4 * KIB;

/** What an entry says about itself. The rest follows from what is in it. */
type OwnInfo = Omit<EntryInfo, "fileCount" | "complete">;

/** An entry of an invented disk, before it has an id and totals. */
export interface Draft {
  info: OwnInfo;
  children: Draft[];
  /** Why the contents of a folder could not be read. */
  unreadable: string | null;
  /** Files with the same text here have the same content. The content of all others is unique. */
  content: string | null;
}

/** An entry of a finished scan. */
export interface Entry {
  item: Item;
  parent: Entry | null;
  children: Entry[];
  unreadable: string | null;
  content: string | null;
}

export const NOW = Date.UTC(2026, 11, 22) / 1000;
export const DAY = 86_400;

function draft(name: string, kind: Kind, over: Partial<OwnInfo> = {}): Draft {
  return {
    info: {
      name,
      kind,
      allocatedBytes: 0,
      apparentBytes: 0,
      modified: NOW - (name.length % 7) * 40 * DAY,
      hardLinked: false,
      countedElsewhere: false,
      boundary: null,
      mounted: null,
      ...over,
    },
    children: [],
    unreadable: null,
    content: null,
  };
}

export function folder(name: string, children: Draft[] = [], over: Partial<OwnInfo> = {}): Draft {
  const { info } = draft(name, "directory", { allocatedBytes: DIRECTORY_BYTES, ...over });
  return { info, children, unreadable: null, content: null };
}

export function unreadableFolder(name: string, reason: string): Draft {
  return { ...folder(name), unreadable: reason };
}

/** A file of `bytes`, which takes whole blocks of 4 KiB. */
export function file(name: string, bytes: number, over: Partial<OwnInfo> = {}): Draft {
  const apparentBytes = Math.round(bytes);
  const allocatedBytes = Math.ceil(apparentBytes / (4 * KIB)) * 4 * KIB;
  return draft(name, "file", { allocatedBytes, apparentBytes, ...over });
}

/** The same file, except that its content has a name. Two files with the same name are duplicates. */
export function holding(content: string, source: Draft): Draft {
  return { ...source, content };
}

/** A mount point. Nothing in it was measured. */
export function mountPoint(name: string, mounted: Mounted): Draft {
  return draft(name, "directory", { boundary: "mountPoint", mounted });
}

/** The same numbers in every run, evenly spread from 0 to 1. */
function sequence(seed: number): () => number {
  let state = seed;
  return () => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    return state / 2 ** 32;
  };
}

function many(count: number, make: (index: number) => Draft): Draft[] {
  return Array.from({ length: count }, (_, index) => make(index));
}

/**
 * An invented disk with something of everything: large models, many small files, a folder that cannot
 * be read, a mount point, hard links, a sparse file, copies of files and names in several scripts.
 * `cached` is the number of files in one very full folder, and `pairs` adds as many groups of two
 * copies each, for a long list of duplicates.
 */
export function inventedDisk(cached = 500, pairs = 0): Draft {
  const random = sequence(7);
  const pad = (index: number, digits: number) => String(index + 1).padStart(digits, "0");
  const photos = (year: number) =>
    folder(
      String(year),
      many(240, (index) => file(`IMG_${pad(index, 4)}.jpg`, (3 + 6 * random()) * MIB)),
      { modified: Date.UTC(year, 11, 31) / 1000 },
    );
  const packages = (count: number, scale: number) =>
    many(count, (index) =>
      folder(
        `package-${pad(index, 3)}`,
        many(3 + Math.floor(12 * random()), (part) =>
          file(`chunk-${pad(part, 2)}.js`, scale * random() ** 4 * MIB),
        ),
      ),
    );

  const albums = [2021, 2022, 2023, 2024, 2025].map(photos);
  // Somebody saved the first photos of the oldest album a second time.
  const [oldest] = albums;
  const saved = oldest?.children.slice(0, 40).map((photo) => ({ ...photo })) ?? [];
  if (oldest) {
    oldest.children = oldest.children.map((photo) => holding(`2021/${photo.info.name}`, photo));
  }

  const history = (megabytes: number) =>
    folder(".git", [
      file("HEAD", 23),
      folder("objects", [file("pack-1.pack", megabytes * MIB)]),
      folder("refs"),
    ]);
  const toolchain = (name: string, gigabytes: number) =>
    folder(name, [
      folder("bin", [file("rustc", 1.1 * MIB)]),
      folder("lib", [file("librustc_driver.so", gigabytes * GIB)]),
    ]);

  return folder("/data", [
    folder("ml-lab", [
      folder("models", [
        file("llama-8b-q4.gguf", 4.9 * GIB, { modified: NOW - 42 * DAY }),
        file("qwen-7b-q5.gguf", 5.3 * GIB, { modified: NOW - DAY }),
        holding("embedder", file("embedder.safetensors", 1.2 * GIB)),
        folder(
          "checkpoints",
          many(8, (index) => file(`step-${String(index + 1)}000.pt`, (0.9 + index / 20) * GIB)),
        ),
      ]),
      folder("datasets", [
        file("reviews.jsonl", 3.4 * GIB),
        folder(
          "images",
          many(900, (index) => file(`${pad(index, 5)}.png`, (0.4 + 3 * random()) * MIB)),
        ),
      ]),
      folder(".venv", [folder("lib", packages(90, 40))]),
      history(38),
      file("train.py", 18 * KIB),
      file("notes.md", 2 * KIB),
    ]),
    folder("web-app", [
      folder("node_modules", packages(320, 6)),
      folder(".next", packages(24, 30)),
      folder("src", packages(12, 0.1)),
      history(64),
      file("package-lock.json", 910 * KIB),
      file("package.json", 1.4 * KIB),
    ]),
    folder("old-shop", [
      folder("node_modules", packages(60, 9)),
      folder("dist", packages(3, 12)),
      folder("src", packages(6, 0.1)),
      history(210),
      file("package.json", 2.1 * KIB),
      file("yarn.lock", 380 * KIB),
    ]),
    folder("cli-tool", [
      folder("target", [
        file(".rustc_info.json", 1.8 * KIB),
        folder("debug", [folder("deps", packages(20, 60))]),
      ]),
      folder("src", [file("main.rs", 7 * KIB)]),
      history(3),
      file("Cargo.lock", 41 * KIB),
      file("Cargo.toml", 1.2 * KIB),
    ]),
    folder("game-engine", [
      folder("build", [
        file("CMakeCache.txt", 24 * KIB),
        folder("CMakeFiles", packages(4, 25)),
        file("libengine.a", 640 * MIB),
      ]),
      folder("assets", [file("terrain.bin", 410 * MIB)]),
      file("CMakeLists.txt", 3 * KIB),
    ]),
    folder("tools", [
      folder("cargo", [folder("registry", packages(15, 20))]),
      folder("pnpm-store", [folder("v10", [folder("files", packages(30, 15))])]),
      folder("rustup", [
        folder("toolchains", [toolchain("stable-x86_64", 1.4), toolchain("1.85.0-x86_64", 1.2)]),
      ]),
    ]),
    folder("photos", albums),
    folder("cache", [
      ...many(cached, (index) => file(`entry-${pad(index, 6)}`, 24 * KIB * random())),
      file("index.db", 310 * MIB),
    ]),
    folder("backups", [
      holding("backup", file("2026-11.tar.zst", 6.1 * GIB, { hardLinked: true })),
      holding("backup", file("latest.tar.zst", 0, { hardLinked: true, countedElsewhere: true })),
      folder(
        "phone",
        saved.map((photo) => holding(`2021/${photo.info.name}`, photo)),
      ),
    ]),
    folder("downloads", [
      holding("installer", file("linux-desktop.iso", 3.7 * GIB)),
      holding("installer", file("linux-desktop (1).iso", 3.7 * GIB)),
      holding("backup", file("2026-11.tar.zst", 6.1 * GIB)),
      holding("embedder", file("embedder.safetensors", 1.2 * GIB)),
      holding("embedder", file("embedder (1).safetensors", 1.2 * GIB)),
      file("manual.pdf", 24 * MIB),
    ]),
    unreadableFolder("private", "Permission denied (os error 13)"),
    mountPoint("usb-drive", { device: "/dev/sdc1", fileSystem: "exfat" }),
    folder("empty"),
    folder("logs", [file("server.log", 1.6 * GIB)]),
    folder("Übersicht & 写真", [file("Ärger mit <b>HTML</b>.txt", 9 * KIB)]),
    file("disk-image.raw", 40 * GIB, { allocatedBytes: 2.5 * GIB }),
    file("holiday.mkv", 7.8 * GIB, { modified: NOW - 500 * DAY }),
    draft("current", "symlink", { apparentBytes: 6 }),
    draft("service.sock", "other"),
    ...(pairs > 0
      ? [
          folder(
            "exports",
            many(pairs, (index) => pair(pad(index, 4))),
          ),
        ]
      : []),
  ]);
}

/** Two copies of one invented export. */
function pair(number: string): Draft {
  const copy = (name: string) => holding(`export-${number}`, file(name, 2 * MIB));
  return folder(`export-${number}`, [copy("table.csv"), copy("table (copy).csv")]);
}

/** Numbers all entries, folders before their contents, and adds up the totals, like a scan does. */
export function scanned(root: Draft): Entry[] {
  const entries: Entry[] = [];
  function add(source: Draft, parent: Entry | null) {
    const { info, unreadable, content } = source;
    const complete = unreadable === null;
    const item = {
      ...info,
      mountId: null,
      id: entries.length,
      fileCount: 0,
      complete,
      change: null,
    };
    const entry: Entry = { item, parent, children: [], unreadable, content };
    entries.push(entry);
    parent?.children.push(entry);
    for (const child of source.children) add(child, entry);
  }
  add(root, null);

  for (const { item, parent } of entries.toReversed()) {
    if (!parent) continue;
    parent.item.allocatedBytes += item.allocatedBytes;
    parent.item.apparentBytes += item.apparentBytes;
    parent.item.complete &&= item.complete;
    if (item.kind === "directory") parent.item.fileCount += item.fileCount;
    else if (item.boundary === null) parent.item.fileCount += 1;
  }
  return entries;
}

export function pathOf(entry: Entry): string {
  if (!entry.parent || entry.item.name.startsWith("/")) return entry.item.name;
  const parent = pathOf(entry.parent);
  return `${parent === "/" ? "" : parent}/${entry.item.name}`;
}

export function idOf(entries: Entry[], path: string): NodeId {
  const found = entries.find((entry) => pathOf(entry) === path);
  if (!found) throw new Error(`the invented disk has no ${path}`);
  return found.item.id;
}
