import { expect, test } from "./harness/fixtures";

interface Volumes {
  mountPoint: string;
}

test("the program starts and lists the volumes that the command lists", async ({ world }) => {
  const printed = JSON.parse(world.cli("volumes", "--json")) as Volumes[] | { volumes: Volumes[] };
  const volumes = Array.isArray(printed) ? printed : printed.volumes;
  const app = await world.start();

  const title =
    volumes.length === 0
      ? "No volumes found"
      : `${String(volumes.length)} volume${volumes.length === 1 ? "" : "s"}`;
  await app.sees("heading", title);
  const page = (await app.run("return document.body.innerText")) as string;
  for (const { mountPoint } of volumes) expect(page.split("\n")).toContain(mountPoint);
  expect(await app.run("return location.protocol")).toBe("tauri:");
});
