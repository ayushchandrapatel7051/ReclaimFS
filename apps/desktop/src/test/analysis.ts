import type {
  AnalysisReport,
  Category,
  CategoryTotal,
  Ecosystem,
  Finding,
  GitState,
  Group,
  Issue,
  Project,
  Reclaimable,
  ToolVersions,
} from "@/bindings";
import { DAY, NOW, pathOf, type Entry } from "./disk";

/** What is known about a finding of the invented disk. Its sizes come from the disk. */
interface KnownFinding extends Pick<Finding, "detector" | "title" | "group" | "ecosystem"> {
  evidence: string[];
  /** Why it needs a look first. */
  review?: string[];
  issues?: Issue[];
  /** The command that brings it back. `null` if its tool does so by itself. */
  command: string | null;
  downloads: boolean;
  cleanup?: string;
  /** What is left of the size when a part has other names elsewhere. */
  freedShare?: number;
  inferred?: boolean;
}

interface KnownProject {
  ecosystems: Ecosystem[];
  git: GitState | null;
  lastCommit?: number;
  lastChange: number;
  issues?: Issue[];
}

const npm = {
  detector: "node-modules",
  title: "npm packages",
  group: "dependencies",
  ecosystem: "node",
  downloads: true,
} satisfies Partial<KnownFinding>;

const toolchain = {
  detector: "rust-toolchain",
  title: "Rust toolchain",
  group: "toolchain",
  ecosystem: "rust",
  review: ["It is an installed tool. Projects can depend on it."],
  downloads: true,
} satisfies Partial<KnownFinding>;

const history = {
  detector: "git-history",
  title: "Git history",
  group: "history",
  ecosystem: "git",
  evidence: ["It holds HEAD, objects and refs, which Git writes."],
  command: null,
  downloads: false,
} satisfies Partial<KnownFinding>;

const FINDINGS: Record<string, KnownFinding> = {
  "web-app/node_modules": {
    ...npm,
    evidence: ["It holds .package-lock.json, which npm writes.", "package.json is next to it."],
    command: "npm ci",
  },
  "web-app/.next": {
    detector: "next-build",
    title: "Next.js build output",
    group: "buildOutput",
    ecosystem: "node",
    evidence: ["It holds BUILD_ID, which Next.js writes.", "package.json is next to it."],
    command: "npm run build",
    downloads: false,
  },
  "web-app/.git": history,
  "ml-lab/.venv": {
    detector: "python-venv",
    title: "Python environment",
    group: "dependencies",
    ecosystem: "python",
    evidence: ["It holds pyvenv.cfg, which Python writes."],
    issues: [
      {
        kind: "noLockfile",
        detail: "There is no lockfile, so a new environment can get other versions.",
      },
    ],
    command: "uv sync",
    downloads: true,
  },
  "ml-lab/.git": history,
  "old-shop/node_modules": {
    ...npm,
    title: "Yarn packages",
    evidence: ["It holds .yarn-integrity, which Yarn writes.", "package.json is next to it."],
    issues: [{ kind: "incomplete", detail: "3 of 41 packages in package.json are not installed." }],
    command: "yarn install --frozen-lockfile",
  },
  "old-shop/dist": {
    detector: "web-build",
    title: "Website build output",
    group: "buildOutput",
    ecosystem: "node",
    evidence: ["package.json is next to it."],
    inferred: true,
    review: ["Nothing in it proves what it is."],
    command: "yarn build",
    downloads: false,
  },
  "old-shop/.git": { ...history, cleanup: "git gc" },
  "cli-tool/target": {
    detector: "cargo-target",
    title: "Rust build output",
    group: "buildOutput",
    ecosystem: "rust",
    evidence: ["It holds .rustc_info.json, which Cargo writes.", "Cargo.toml is next to it."],
    command: "cargo build",
    downloads: true,
    cleanup: "cargo clean",
  },
  "cli-tool/.git": history,
  "game-engine/build": {
    detector: "cmake-build",
    title: "CMake build output",
    group: "buildOutput",
    ecosystem: "cpp",
    evidence: ["It holds CMakeCache.txt and CMakeFiles, which CMake writes."],
    review: ["There are no presets, so the options of this build would be lost."],
    command: null,
    downloads: false,
  },
  "tools/cargo/registry": {
    detector: "cargo-registry",
    title: "Cargo packages",
    group: "cache",
    ecosystem: "rust",
    evidence: ["It holds CACHEDIR.TAG, which marks a cache."],
    command: null,
    downloads: true,
  },
  "tools/pnpm-store": {
    detector: "pnpm-store",
    title: "pnpm store",
    group: "cache",
    ecosystem: "node",
    evidence: ["It holds v10/files, which pnpm writes."],
    command: null,
    downloads: true,
    cleanup: "pnpm store prune",
    freedShare: 0.4,
  },
  "tools/rustup/toolchains/stable-x86_64": {
    ...toolchain,
    evidence: ["It holds bin/rustc."],
    command: "rustup toolchain install stable",
    cleanup: "rustup toolchain uninstall stable",
  },
  "tools/rustup/toolchains/1.85.0-x86_64": {
    ...toolchain,
    evidence: ["It holds bin/rustc."],
    command: "rustup toolchain install 1.85.0",
    cleanup: "rustup toolchain uninstall 1.85.0",
  },
};

const PROJECTS: Record<string, KnownProject> = {
  "web-app": {
    ecosystems: ["node"],
    git: { type: "clean" },
    lastCommit: NOW - 2 * DAY,
    lastChange: NOW - 2 * DAY,
  },
  "ml-lab": {
    ecosystems: ["python"],
    git: { type: "changed", count: 3 },
    lastCommit: NOW - 20 * DAY,
    lastChange: NOW - DAY,
  },
  "old-shop": {
    ecosystems: ["node"],
    git: { type: "clean" },
    lastCommit: NOW - 610 * DAY,
    lastChange: NOW - 610 * DAY,
    issues: [
      { kind: "abandoned", detail: "Its source and its last commit are older than 180 days." },
    ],
  },
  "cli-tool": {
    ecosystems: ["rust"],
    git: { type: "clean" },
    lastCommit: NOW - 90 * DAY,
    lastChange: NOW - 90 * DAY,
  },
  "game-engine": {
    ecosystems: ["cpp"],
    git: { type: "unknown", reason: "Git took too long" },
    lastChange: NOW - 45 * DAY,
  },
};

const CATEGORIES: Record<string, Category> = {
  "ml-lab": "development",
  "ml-lab/models": "aiModels",
  "web-app": "development",
  "old-shop": "development",
  "cli-tool": "development",
  "game-engine": "development",
  tools: "development",
  "tools/cargo/registry": "caches",
  "tools/pnpm-store": "caches",
  photos: "media",
  "holiday.mkv": "media",
  cache: "caches",
  trash: "trash",
};

const VERSIONS: { name: string; at: Record<string, string> }[] = [
  {
    name: "Rust",
    at: {
      "1.100.1": "tools/rustup/toolchains/stable-x86_64",
      "1.85.0": "tools/rustup/toolchains/1.85.0-x86_64",
    },
  },
];

const exact = (bytes: number): Reclaimable => ({ type: "exact", bytes });
const bytesOf = (amount: Reclaimable) => (amount.type === "unknown" ? 0 : amount.bytes);
const isWithin = (path: string, folder: string) => path === folder || path.startsWith(`${folder}/`);

/** What `reclaimfs-core` would recognise on the invented disk. `keep` are the folders to keep. */
export function analysisOf(entries: Entry[], keep: string[]): AnalysisReport {
  const [root] = entries;
  if (!root) throw new Error("the disk has no entries");
  const rootPath = root.item.name.startsWith("/") ? root.item.name : "/data";
  const inside = new Map(entries.map((entry) => [pathOf(entry).slice(rootPath.length + 1), entry]));
  const keptBy = (path: string) => keep.find((folder) => isWithin(path, folder)) ?? null;

  const findings: Finding[] = [];
  for (const [path, known] of Object.entries(FINDINGS)) {
    const entry = inside.get(path);
    if (entry) findings.push(finding(entry, known, keptBy(pathOf(entry))));
  }
  const projects: Project[] = [];
  for (const [path, known] of Object.entries(PROJECTS)) {
    const entry = inside.get(path);
    if (entry) projects.push(project(entry, known, findings, keptBy(pathOf(entry))));
  }
  for (const item of findings) {
    item.project = projects.find(({ path }) => isWithin(item.path, path))?.id ?? null;
  }
  const versions: ToolVersions[] = VERSIONS.map(({ name, at }) => ({
    name,
    installed: Object.entries(at).flatMap(([version, path]) => {
      const entry = inside.get(path);
      return entry ? [{ version, finding: entry.item.id }] : [];
    }),
  })).filter(({ installed }) => installed.length > 1);

  const total = (risks: Finding["risk"][]) => exact(freedBy(findings, risks));
  return {
    analysis: {
      projects: projects.sort(byAmount),
      findings: findings.sort(byAmount),
      categories: categories(inside, root, findings),
      versions,
      lowRisk: total(["low"]),
      reclaimable: total(["low", "review"]),
    },
    projectCount: projects.length,
    findingCount: findings.length,
  };
}

function freedBy(findings: Finding[], risks: Finding["risk"][]): number {
  return findings
    .filter(({ risk }) => risks.includes(risk))
    .reduce((sum, { reclaimable }) => sum + bytesOf(reclaimable), 0);
}

function byAmount(a: Finding | Project, b: Finding | Project): number {
  return bytesOf(b.reclaimable) - bytesOf(a.reclaimable) || (a.path < b.path ? -1 : 1);
}

function finding({ item, parent }: Entry, known: KnownFinding, kept: string | null): Finding {
  const { review = [], issues = [], freedShare = 1, inferred = false, command, ...rest } = known;
  const { downloads, cleanup = null, ...shown } = rest;
  const holder = parent ? PROJECTS[parent.item.name] : undefined;
  const reasons: string[] = [];
  if (known.group === "history") {
    reasons.push("ReclaimFS never removes the history of a repository.");
  }
  if (kept !== null) reasons.push("You chose to keep what is in this folder.");
  if (known.group !== "history" && holder?.git?.type === "changed") {
    const { count } = holder.git;
    reasons.push(`The repository around it has ${String(count)} uncommitted changes.`);
  }
  if (known.group !== "history" && holder?.git?.type === "unknown") {
    const { reason } = holder.git;
    reasons.push(
      `The repository around it may have uncommitted changes, because Git could not be asked: ${reason}.`,
    );
  }
  const blocking = issues.filter(({ kind }) =>
    ["noManifest", "noLockfile", "localPackages"].includes(kind),
  );
  const look = [...blocking.map(({ detail }) => detail), ...review];
  return {
    ...shown,
    id: item.id,
    path: parent ? `${pathOf(parent)}/${item.name}` : item.name,
    project: null,
    allocatedBytes: item.allocatedBytes,
    complete: item.complete,
    modified: item.modified,
    reclaimable: exact(Math.round((item.allocatedBytes * freedShare) / 4096) * 4096),
    confidence: inferred ? "inferred" : "confirmed",
    risk: reasons.length > 0 ? "protected" : look.length > 0 ? "review" : "low",
    reasons: reasons.length > 0 ? reasons : look,
    issues,
    restoration: { command, downloads },
    cleanup,
  };
}

function project(
  entry: Entry,
  { ecosystems, git, lastCommit, lastChange, issues = [] }: KnownProject,
  findings: Finding[],
  kept: string | null,
): Project {
  const { item } = entry;
  const path = pathOf(entry);
  const own = findings.filter((found) => isWithin(found.path, path));
  const bytesIn = (groups: Group[]) =>
    own
      .filter(({ group }) => groups.includes(group))
      .reduce((sum, { allocatedBytes }) => sum + allocatedBytes, 0);
  const historyBytes = bytesIn(["history"]);
  const dependencyBytes = bytesIn(["dependencies"]);
  const buildBytes = bytesIn(["buildOutput", "cache"]);
  return {
    id: item.id,
    name: item.name,
    path,
    ecosystems,
    git,
    allocatedBytes: item.allocatedBytes,
    sourceBytes: item.allocatedBytes - historyBytes - dependencyBytes - buildBytes,
    historyBytes,
    dependencyBytes,
    buildBytes,
    complete: item.complete,
    reclaimable: exact(freedBy(own, ["low", "review"])),
    lastChange,
    lastCommit: lastCommit ?? null,
    issues,
    keptBy: kept,
  };
}

/** Every entry is in the category of the nearest folder that has one. */
function categories(inside: Map<string, Entry>, root: Entry, findings: Finding[]): CategoryTotal[] {
  const bytes = new Map<Category, number>([["other", root.item.allocatedBytes]]);
  const incomplete = new Set<Category>();
  const add = (category: Category, amount: number) => {
    bytes.set(category, (bytes.get(category) ?? 0) + amount);
  };
  const categoryOf = (path: string): Category => {
    for (let at = path; at !== ""; at = at.slice(0, Math.max(0, at.lastIndexOf("/")))) {
      const category = CATEGORIES[at];
      if (category) return category;
    }
    return "other";
  };
  for (const [path, category] of Object.entries(CATEGORIES)) {
    const entry = inside.get(path);
    if (!entry) continue;
    add(category, entry.item.allocatedBytes);
    add(categoryOf(path.slice(0, Math.max(0, path.lastIndexOf("/")))), -entry.item.allocatedBytes);
  }
  for (const [path, { unreadable }] of inside) {
    if (unreadable !== null) incomplete.add(categoryOf(path));
  }
  const rootPath = root.item.name.startsWith("/") ? root.item.name : "/data";
  return [...bytes]
    .filter(([, allocatedBytes]) => allocatedBytes > 0)
    .map(([category, allocatedBytes]): CategoryTotal => {
      const known = findings.filter(
        ({ path }) => categoryOf(path.slice(rootPath.length + 1)) === category,
      );
      return {
        category,
        allocatedBytes,
        complete: !incomplete.has(category),
        reclaimable:
          known.length > 0 ? exact(freedBy(known, ["low", "review"])) : { type: "unknown" },
      };
    })
    .sort(
      (a, b) =>
        Number(a.category === "other") - Number(b.category === "other") ||
        b.allocatedBytes - a.allocatedBytes,
    );
}
