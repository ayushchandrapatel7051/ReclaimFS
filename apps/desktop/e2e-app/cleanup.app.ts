import { join, relative } from "node:path";
import { below, contents, makeProjects, without } from "./harness/disk";
import { expect, test, type App, type World } from "./harness/fixtures";

const PICKED = ["web-app/.next", "web-app/node_modules"];

async function preview(world: World): Promise<App> {
  makeProjects(world);
  const app = await world.scan();
  await app.click("tab", "Projects");
  await app.click("checkbox", "Select everything of low risk in web-app");
  await app.click("button", "Preview cleanup");
  await app.sees("button", "Move 2 folders to the trash");
  return app;
}

/** What the trash holds, by the place that each entry came from. */
function inTrash(world: World): Record<string, Record<string, string>> {
  const all = contents(world.trash);
  const found: Record<string, Record<string, string>> = {};
  for (const info of Object.keys(below(all, "info"))) {
    const name = info.replace(/\.trashinfo$/, "");
    const text = world.read(join(world.trash, "info", info));
    const from = decodeURIComponent(/^Path=(.*)$/m.exec(text)?.[1] ?? "");
    found[relative(world.data, from)] = below(all, `files/${name}`);
  }
  return found;
}

async function approve(app: App): Promise<void> {
  await app.click("button", "Move 2 folders to the trash");
  await app.waitForText("dialog", undefined, /Moved to the trash/);
  await app.click("button", "Close");
  await app.click("button", "Back to overview");
  await app.click("button", "Cleanups");
}

test("a preview that is cancelled changes nothing on the disk", async ({ world }) => {
  const app = await preview(world);
  const before = contents(world.data);
  // The page behind the dialog does not scroll.
  expect(await app.run("return getComputedStyle(document.documentElement).overflow")).toBe(
    "hidden",
  );
  await app.click("button", "Cancel");
  await expect.poll(() => app.count("dialog")).toBe(0);
  expect(contents(world.data)).toEqual(before);
  expect(world.exists(join(world.trash, "files"))).toBe(false);
});

test("an approved cleanup moves exactly what was picked, and it can be put back", async ({
  world,
}) => {
  const app = await preview(world);
  const before = contents(world.data);
  await approve(app);

  expect(contents(world.data)).toEqual(without(before, PICKED));
  expect(inTrash(world)).toEqual(
    Object.fromEntries(PICKED.map((path) => [path, below(before, path)])),
  );

  await app.click("checkbox", /^Select all 2 in the trash$/);
  await app.click("button", "Put back");
  await app.click("button", "Put back 2 folders");
  await app.waitForText("dialog", undefined, /2 items were put back|Put back/);
  await app.click("button", "Close");
  expect(contents(world.data)).toEqual(before);
  expect(inTrash(world)).toEqual({});
});

test("removing for good removes only what was chosen", async ({ world }) => {
  const app = await preview(world);
  const before = contents(world.data);
  await approve(app);

  await app.click("checkbox", "Select npm packages");
  await app.click("button", "Remove for good");
  await app.click("button", "Remove 1 folder for good");
  await app.waitForText("dialog", undefined, /Removed for good/);
  await app.click("button", "Close");

  expect(inTrash(world)).toEqual({ "web-app/.next": below(before, "web-app/.next") });
  expect(contents(world.data)).toEqual(without(before, PICKED));
});
