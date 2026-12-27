import { chmodSync, linkSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { formatBytes } from "../src/lib/format";
import { diskUsage, makeProjects, write } from "./harness/disk";
import { expect, test } from "./harness/fixtures";

test("a scan shows the same total as du and says what it could not read", async ({ world }) => {
  makeProjects(world);
  write(world.data, { "assets/photo.raw": Buffer.alloc(200_000, 1), "private/secret.txt": "x" });
  mkdirSync(join(world.data, "links"));
  linkSync(join(world.data, "assets/photo.raw"), join(world.data, "links/same-photo.raw"));
  // A name that is not UTF-8.
  writeFileSync(Buffer.concat([Buffer.from(`${world.data}/assets/caf`), Buffer.from([0xe9])]), "x");
  chmodSync(join(world.data, "private"), 0o000);

  const app = await world.scan();

  // Below 1 MiB one block more or less changes what is written.
  const bytes = diskUsage(world.data);
  expect(bytes).toBeLessThan(1024 * 1024);
  expect(await app.run("return document.querySelector('main header').innerText")).toContain(
    `At least ${formatBytes(bytes)} used`,
  );
  await app.click("button", "1 folder could not be read");
  await app.waitForText("panel", "About this scan", /private/);

  await app.click("tab", "Folders");
  await app.click("button", "Open assets");
  await app.waitForText("grid", "Contents of assets", /caf\uFFFD/);
});
