import { noise, write } from "./harness/disk";
import { test } from "./harness/fixtures";

test("a second scan shows what has changed", async ({ world }) => {
  write(world.data, { "docs/readme.txt": "x" });
  world.cli("scan", world.data);
  write(world.data, { "downloads/large.bin": noise(3) });

  const app = await world.start();
  await app.click("button", `Scan again: ${world.data}`);
  await app.sees("heading", "Folders");
  await app.click("tab", "Changes");
  await app.waitForText("panel", "Changes", /downloads/);
  await app.waitForText("panel", "Changes", /\+3\.0 MiB/);
});
