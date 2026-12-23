import { makeManyProjects } from "./harness/disk";
import { expect, test } from "./harness/fixtures";

test("after a kill in the middle of a cleanup the next start says what happened", async ({
  world,
}) => {
  const folders = makeManyProjects(world, 30, 400);
  const app = await world.scan();
  await app.click("tab", "Projects");
  await app.click("checkbox", /^Select everything of low risk:/);
  await app.click("button", "Preview cleanup");
  await app.click("button", "Move 30 folders to the trash");

  const moved = () => folders.filter((folder) => !world.exists(folder));
  // Looked at without a pause, so that the kill comes while the others are still to be done.
  const end = Date.now() + 30_000;
  while (moved().length === 0 && Date.now() < end) {
    await new Promise((resolve) => setImmediate(resolve));
  }
  app.kill();
  const gone = moved();
  expect(gone.length).toBeGreaterThan(0);
  expect(gone.length).toBeLessThan(folders.length);

  const again = await world.start();
  await again.click("button", "Cleanups");
  await again.sees("list", "In the trash");
  const listed = (name: string) =>
    again.run(
      `return [...document.querySelectorAll('ul[aria-label="' + arguments[0] + '"] > li')]
         .map((item) => item.innerText)`,
      name,
    ) as Promise<string[]>;
  const trashed = await listed("In the trash");
  const others = (await again.count("list", "History")) === 0 ? [] : await listed("History");

  for (const folder of folders) {
    const says = (items: string[]) => items.filter((item) => item.split("\n").includes(folder));
    if (gone.includes(folder)) {
      expect(says(trashed), folder).toHaveLength(1);
      expect(says(others), folder).toHaveLength(0);
    } else {
      expect(says(trashed), folder).toHaveLength(0);
      for (const item of says(others)) expect(item).toContain("Not moved to the trash.");
    }
  }
  expect(moved()).toEqual(gone);
});
