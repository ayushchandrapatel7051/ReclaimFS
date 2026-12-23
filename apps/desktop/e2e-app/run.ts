// Runs the tests of the packaged app.
//
//   RECLAIMFS_APP=/usr/bin/reclaimfs-desktop npm run test:app [-- --no-network] [-- <for Playwright>]
//
//   RECLAIMFS_APP           the program to test: the installed one or the AppImage (absolute path)
//   RECLAIMFS_CLI           the command `reclaimfs`, by default next to the program
//   RECLAIMFS_WEBDRIVER     by default /usr/bin/WebKitWebDriver
//   RECLAIMFS_TEST_RESULTS  everything that is written goes here, by default target/app-tests
//   --no-network            runs everything in a network namespace of its own, which needs bwrap
//
// Exit status: 0 passed, 1 failed, 2 skipped because something that the tests need is missing.
import { spawnSync } from "node:child_process";
import { accessSync, constants, mkdirSync, statfsSync } from "node:fs";
import { createRequire } from "node:module";
import { delimiter, dirname, isAbsolute, join, resolve } from "node:path";

function skip(reason: string): never {
  console.error(`SKIPPED: tests of the packaged app: ${reason}`);
  process.exit(2);
}

function isProgram(path: string): boolean {
  try {
    accessSync(path, constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

const onPath = (name: string) =>
  (process.env.PATH ?? "").split(delimiter).some((folder) => isProgram(join(folder, name)));

const args = process.argv.slice(2);
const offline = args.includes("--no-network");

const app = process.env.RECLAIMFS_APP;
if (!app) skip("RECLAIMFS_APP does not say which program to test");
if (!isAbsolute(app)) skip("RECLAIMFS_APP is not an absolute path");
if (!isProgram(app)) skip(`there is no program at ${app}`);

const cli = process.env.RECLAIMFS_CLI ?? join(dirname(app), "reclaimfs");
if (!isProgram(cli)) skip(`the command is not at ${cli}, set RECLAIMFS_CLI`);

const driver = process.env.RECLAIMFS_WEBDRIVER ?? "/usr/bin/WebKitWebDriver";
if (!isProgram(driver)) skip(`there is no WebKitWebDriver at ${driver}, set RECLAIMFS_WEBDRIVER`);

for (const name of ["Xvfb", "dbus-daemon", "git", ...(offline ? ["bwrap"] : [])]) {
  if (!onPath(name)) skip(`${name} is not installed`);
}

const results = resolve(
  process.env.RECLAIMFS_TEST_RESULTS ?? join(import.meta.dirname, "../../../target/app-tests"),
);

// The program does not move anything on a volume that does not number files in a lasting way, such as
// these, so the tests of cleanups could only fail there.
const PASSING = new Map([
  [0x01021994, "tmpfs"],
  [0x858458f6, "ramfs"],
  [0x794c7630, "overlayfs"],
]);
mkdirSync(results, { recursive: true });
const volume = PASSING.get(statfsSync(results).type);
if (volume) skip(`${results} is on ${volume}, set RECLAIMFS_TEST_RESULTS to a folder on a disk`);

const playwright = [
  process.execPath,
  join(dirname(createRequire(import.meta.url).resolve("@playwright/test/package.json")), "cli.js"),
  "test",
  "--config",
  join(import.meta.dirname, "playwright.config.ts"),
  ...args.filter((arg) => arg !== "--no-network"),
];
const [program = "", ...rest] = offline
  ? ["bwrap", "--dev-bind", "/", "/", "--unshare-net", "--die-with-parent", "--", ...playwright]
  : playwright;

const { status } = spawnSync(program, rest, {
  stdio: "inherit",
  env: {
    ...process.env,
    RECLAIMFS_APP: app,
    RECLAIMFS_CLI: cli,
    RECLAIMFS_WEBDRIVER: driver,
    RECLAIMFS_TEST_RESULTS: results,
    ...(offline ? { RECLAIMFS_OFFLINE: "1" } : {}),
    // Otherwise Playwright keeps what it translates in the temporary folder of the system.
    PWTEST_CACHE_DIR: join(results, "cache"),
  },
});
process.exit(status ?? 1);
