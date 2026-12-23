import { makeProjects, noise, write } from "./harness/disk";
import { expect, test, type App } from "./harness/fixtures";

const folder = (app: App) =>
  app.run("return document.querySelector('[aria-current=location]').textContent");

test("the list and the map show the same folder, also with the keyboard", async ({ world }) => {
  makeProjects(world);
  write(world.data, { "videos/raw/clip.bin": noise(4), "videos/notes.txt": "x" });
  const app = await world.scan();

  // Largest first, so the first row is `videos`.
  await app.focus("row", /videos/);
  await app.press("Enter");
  await app.sees("grid", "Contents of videos");
  await app.sees("listbox", "Map of videos");
  await app.waitForText("grid", "Contents of videos", /raw[\s\S]*notes\.txt/);

  // Into `raw` with the map, and back with it.
  await app.focus("listbox", "Map of videos");
  await app.press("Home", "Enter");
  await app.sees("grid", "Contents of raw");
  await app.sees("listbox", "Map of raw");
  await expect.poll(() => folder(app)).toBe("raw");

  await app.press("Backspace");
  await app.sees("grid", "Contents of videos");
  await app.sees("listbox", "Map of videos");

  await app.focus("row", /raw/);
  await app.press("Backspace");
  await app.sees("listbox", /^Map of .*projects$/);
});
