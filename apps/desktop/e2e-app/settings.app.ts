import { readdirSync } from "node:fs";
import { join } from "node:path";
import { makeProjects } from "./harness/disk";
import { expect, test, type App, type World } from "./harness/fixtures";

const remembered = (app: App) =>
  app.run("return document.querySelector('main input[type=checkbox]').checked");

/** What the web view has on the disk of what the page asked it to remember. */
function storedByTheWebView(world: World): string {
  const folder = join(
    world.home,
    ".local/share/io.github.ayushchandrapatel7051.reclaimfs/localstorage",
  );
  if (!world.exists(folder)) return "";
  return readdirSync(folder)
    .map((name) => world.read(join(folder, name)))
    .join("");
}

test("settings survive a restart", async ({ world }) => {
  makeProjects(world);
  const app = await world.start();
  await app.click("radio", "Dark");
  await app.click("button", "Settings");
  await app.type("textbox", "Leave out by name", "*.iso\uE007");
  await app.waitForText("list", "Left out of scans", /\*\.iso/);
  await app.click("checkbox", /^Remember scans/);
  await expect.poll(() => remembered(app)).toBe(false);
  // The web view writes this a while after the click, and ending the program before loses it.
  await expect.poll(() => storedByTheWebView(world)).toContain("reclaimfs.appearance");
  await app.quit();

  const again = await world.start();
  expect(await again.run("return document.documentElement.dataset.appearance")).toBe("dark");
  await again.click("button", "Settings");
  await again.waitForText("list", "Left out of scans", /\*\.iso/);
  await expect.poll(() => remembered(again)).toBe(false);
});
