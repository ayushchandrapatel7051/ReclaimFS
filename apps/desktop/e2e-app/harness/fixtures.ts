// Each test gets folders of its own for home, settings, database and trash, and the means to start
// the program in them. Nothing of the user who runs the tests is read or changed.
import { execFileSync, spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { test as base, expect } from "@playwright/test";
import { App, type Folders } from "./app";
import { killEverythingWithHome } from "./processes";

export { expect };
export type { App };

export class World {
  private readonly apps: App[] = [];
  readonly home: string;
  /** Where the trees to scan are made. */
  readonly data: string;
  /** The trash of the home folder, where everything of the test goes. */
  readonly trash: string;
  readonly folders: Folders;

  readonly work: string;

  constructor(work: string) {
    this.work = work;
    this.home = join(work, "home");
    this.data = join(this.home, "projects");
    this.trash = join(this.home, ".local/share/Trash");
    const runtime = join(work, "run");
    const temporary = join(work, "tmp");
    for (const folder of [this.data, runtime, temporary]) mkdirSync(folder, { recursive: true });
    chmodSync(runtime, 0o700);
    this.folders = {
      work,
      // Nothing is taken over from the person who runs the tests, except where programs are.
      env: {
        PATH: process.env.PATH,
        LANG: "C.UTF-8",
        TZ: "UTC",
        HOME: this.home,
        XDG_DATA_HOME: join(this.home, ".local/share"),
        XDG_CONFIG_HOME: join(this.home, ".config"),
        XDG_CACHE_HOME: join(this.home, ".cache"),
        XDG_RUNTIME_DIR: runtime,
        TMPDIR: temporary,
        GDK_BACKEND: "x11",
        GTK_USE_PORTAL: "0",
        NO_AT_BRIDGE: "1",
        // There may be no FUSE to mount an AppImage with. Without one this does nothing.
        APPIMAGE_EXTRACT_AND_RUN: "1",
      },
    };
  }

  async start(extra: NodeJS.ProcessEnv = {}): Promise<App> {
    const app = await App.start(this.folders, extra);
    this.apps.push(app);
    return app;
  }

  /** Runs the command `reclaimfs` in the folders of the test and returns what it prints. */
  cli(...args: string[]): string {
    const program = process.env.RECLAIMFS_CLI ?? "";
    const result = spawnSync(program, args, { env: this.folders.env, encoding: "utf8" });
    // 3 means that some folders could not be read, which some trees are made for.
    if (result.status !== 0 && result.status !== 3) {
      throw new Error(`reclaimfs ${args.join(" ")}: ${result.stderr}`);
    }
    return result.stdout;
  }

  exists(path: string): boolean {
    return existsSync(path);
  }

  read(path: string): string {
    return readFileSync(path, "utf8");
  }

  git(folder: string, ...args: string[]): void {
    const identity = ["-c", "user.name=Test", "-c", "user.email=test@localhost"];
    execFileSync("git", ["-C", folder, ...identity, ...args], { env: this.folders.env });
  }

  /**
   * Starts the program with `folder` among those scanned before, and scans it from there. The dialog
   * that chooses a folder belongs to GTK, which a driver of a web view cannot reach.
   */
  async scan(folder: string = this.data): Promise<App> {
    this.cli("scan", folder);
    const app = await this.start();
    await app.click("button", `Scan again: ${folder}`);
    await app.sees("heading", "Folders");
    return app;
  }

  async finish(failed: boolean): Promise<void> {
    const problems: string[] = [];
    for (const [index, app] of this.apps.entries()) {
      if (app.running) {
        const errors = await app.errors().catch(() => []);
        problems.push(...errors);
        if (failed || errors.length > 0) {
          await app.keep(this.work, `failure-${String(index + 1)}`).catch(() => undefined);
        }
        await app.quit().catch(() => undefined);
      }
      const panics = readFileSync(app.log, "utf8").match(/^.*panicked at.*$/gm);
      problems.push(...(panics ?? []));
    }
    killEverythingWithHome(this.home);
    unlock(this.data);
    expect(problems, "errors of the page and panics of the program").toEqual([]);
  }
}

/** Gives back the rights that a test took away, so that its folder can be removed. */
function unlock(folder: string): void {
  chmodSync(folder, 0o755);
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    if (entry.isDirectory()) unlock(join(folder, entry.name));
  }
}

export const test = base.extend<{ world: World }>({
  // eslint-disable-next-line no-empty-pattern -- Playwright wants to see which fixtures are used.
  world: async ({}, provide, testInfo) => {
    mkdirSync(testInfo.outputDir, { recursive: true });
    const world = new World(testInfo.outputDir);
    await provide(world);
    await world.finish(testInfo.status !== testInfo.expectedStatus);
  },
});
