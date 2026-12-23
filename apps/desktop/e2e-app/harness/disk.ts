// The trees that the tests scan, and what is on the disk before and after.
import { createHash, randomBytes } from "node:crypto";
import { execFileSync, spawnSync } from "node:child_process";
import {
  lstatSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  readlinkSync,
  writeFileSync,
} from "node:fs";
import { dirname, join } from "node:path";
import type { World } from "./fixtures";

export function write(root: string, files: Record<string, string | Buffer>): void {
  for (const [path, content] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), content);
  }
}

/** Content that compresses badly and equals nothing else. */
export const noise = (mebibytes: number) => randomBytes(mebibytes * 1024 * 1024);

function commit(world: World, folder: string): void {
  world.git(folder, "init", "--quiet");
  world.git(folder, "add", "--all");
  world.git(folder, "commit", "--quiet", "--message", "first");
}

/** The list that npm writes of what it installed. What is not in it could be a person's. */
const installed = (names: string[]) =>
  JSON.stringify({
    lockfileVersion: 3,
    packages: Object.fromEntries(names.map((name) => [`node_modules/${name}`, {}])),
  });

/**
 * Two projects as the tools leave them, as in the samples of the detectors: `web-app` with nothing
 * uncommitted, whose packages and build output can go, and `ml-lab` with a change that no commit has,
 * so that nothing in it can.
 */
export function makeProjects(world: World): void {
  write(world.data, {
    "web-app/.gitignore": "node_modules\n.next\n",
    "web-app/package.json": `{"scripts": {"build": "next build"}, "dependencies": {"next": "16.0.0"}}`,
    "web-app/package-lock.json": `{"lockfileVersion": 3}`,
    "web-app/node_modules/.package-lock.json": installed(["next"]),
    "web-app/node_modules/next/package.json": `{"name": "next", "version": "16.0.0"}`,
    "web-app/.next/BUILD_ID": "x1Y2z3",
    "web-app/.next/build-manifest.json": "{}",
    "web-app/.next/static/chunks/main.js": "0",
    "ml-lab/.gitignore": ".venv\n",
    "ml-lab/pyproject.toml": `[project]\nname = "ml-lab"\n`,
    "ml-lab/uv.lock": "version = 1\n",
    "ml-lab/.venv/pyvenv.cfg": "home = /usr/bin\n",
    "ml-lab/.venv/bin/activate": "# generated\n",
    "ml-lab/.venv/lib/python3.12/site-packages/six.py": "0\n",
  });
  commit(world, join(world.data, "web-app"));
  commit(world, join(world.data, "ml-lab"));
  writeFileSync(join(world.data, "ml-lab/pyproject.toml"), "# not committed\n", { flag: "a" });
}

/** Many projects of which the packages can go, so that a cleanup of them takes a while. */
export function makeManyProjects(world: World, projects: number, filesEach: number): string[] {
  const packages = Array.from({ length: 20 }, (_, part) => `part-${String(part)}`);
  return Array.from({ length: projects }, (_, index) => {
    const name = `app-${String(index).padStart(2, "0")}`;
    const files: Record<string, string> = {
      [`${name}/package.json`]: `{"dependencies": {}}`,
      [`${name}/package-lock.json`]: "{}",
      [`${name}/node_modules/.package-lock.json`]: installed(packages),
    };
    for (let file = 0; file < filesEach; file += 1) {
      files[`${name}/node_modules/part-${String(file % packages.length)}/${String(file)}.js`] = "0";
    }
    write(world.data, files);
    return join(world.data, name, "node_modules");
  });
}

/** What GNU `du` counts, which is what a scan has to show. */
export function diskUsage(folder: string): number {
  const program = spawnSync("gnudu", ["--version"]).status === 0 ? "gnudu" : "du";
  const version = execFileSync(program, ["--version"], { encoding: "utf8" });
  if (!version.includes("GNU")) throw new Error(`${program} is not GNU du`);
  // It ends with 1 for a folder that cannot be read, and still says the total of the rest.
  const { stdout } = spawnSync(program, ["--summarize", "--block-size=1", folder], {
    encoding: "utf8",
  });
  return Number(stdout.split("\t")[0]);
}

/**
 * Everything below a folder: kind, rights, content and time of change. Names are read as bytes, one
 * character each, because not every name is UTF-8. The time of a folder is left out, since it changes
 * when something in it is moved away and back.
 */
export function contents(folder: string): Record<string, string> {
  const found: Record<string, string> = {};
  const visit = (path: Buffer, name: string) => {
    for (const entry of readdirSync(path, { encoding: "buffer" })) {
      const full = Buffer.concat([path, Buffer.from("/"), entry]);
      const relative = name + entry.toString("latin1");
      const stats = lstatSync(full);
      const about = [(stats.mode & 0o7777).toString(8)];
      if (stats.isDirectory()) {
        found[`${relative}/`] = about.join(" ");
        visit(full, `${relative}/`);
        continue;
      }
      about.push(String(stats.mtimeMs));
      if (stats.isSymbolicLink()) about.push(readlinkSync(full));
      else about.push(createHash("sha256").update(readFileSync(full)).digest("hex"));
      found[relative] = about.join(" ");
    }
  };
  visit(Buffer.from(folder), "");
  return found;
}

/** The entries of `all` that lie below `folder`, named relative to it. */
export function below(all: Record<string, string>, folder: string): Record<string, string> {
  return Object.fromEntries(
    Object.entries(all)
      .filter(([path]) => path.startsWith(`${folder}/`) && path !== `${folder}/`)
      .map(([path, about]) => [path.slice(folder.length + 1), about]),
  );
}

/** `all` without the folders and everything in them. */
export function without(all: Record<string, string>, folders: string[]): Record<string, string> {
  return Object.fromEntries(
    Object.entries(all).filter(
      ([path]) => !folders.some((folder) => path.startsWith(`${folder}/`)),
    ),
  );
}
