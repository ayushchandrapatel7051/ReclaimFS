import { makeProjects, noise, write } from "./harness/disk";
import { expect, test, type App } from "./harness/fixtures";

const folder = (app: App) =>
  app.run("return document.querySelector('[aria-current=location]').textContent");

test("the mouse wheel scrolls the list without first clicking the scroll bar", async ({
  world,
}) => {
  for (let index = 0; index < 80; index++) {
    write(world.data, { [`file-${String(index)}.txt`]: "x" });
  }
  const app = await world.scan();
  const grid = `Contents of ${world.data}`;
  await app.sees("grid", grid);
  const top = () => app.run("return document.querySelector('[role=grid]').scrollTop");
  expect(await top()).toBe(0);
  await app.wheel("grid", grid, 160);
  await expect.poll(top).toBeGreaterThan(0);
  await app.wheel("grid", grid, -160);
  await expect.poll(top).toBe(0);
});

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
