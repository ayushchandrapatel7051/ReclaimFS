import { contents, noise, write } from "./harness/disk";
import { expect, test } from "./harness/fixtures";

test("files with the same content are found, and looking changes nothing", async ({ world }) => {
  const same = noise(2);
  write(world.data, {
    "photos/holiday.raw": same,
    "backup/holiday-copy.raw": same,
    // As large, so that only the content tells them apart.
    "photos/other.raw": noise(2),
  });
  const before = contents(world.data);
  const app = await world.scan();
  await app.click("tab", "Duplicates");
  await app.click("button", "Look for duplicates");

  const groups = "Groups of files with the same content";
  await app.waitForText("list", groups, /2 files, 2\.0 MiB each/);
  await app.sees("checkbox", "Select holiday.raw");
  await app.sees("checkbox", "Select holiday-copy.raw");
  expect(await app.count("checkbox", "Select other.raw")).toBe(0);
  expect(contents(world.data)).toEqual(before);
});
