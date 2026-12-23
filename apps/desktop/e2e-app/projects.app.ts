import { makeProjects } from "./harness/disk";
import { expect, test } from "./harness/fixtures";

test("a clean project can be picked and one with an uncommitted change cannot", async ({
  world,
}) => {
  makeProjects(world);
  const app = await world.scan();
  await app.click("tab", "Projects");

  await app.sees("checkbox", "Select everything of low risk in web-app");
  await app.waitForText("table", "Projects", /ml-lab[\s\S]*1 uncommitted change/);
  expect(await app.count("checkbox", /ml-lab/)).toBe(0);

  await app.click("button", "ml-lab");
  await app.sees("heading", "Python environment");
  expect(await app.count("checkbox", /^Select Python environment/)).toBe(0);

  await app.click("button", "web-app");
  await app.click("checkbox", "Select npm packages in web-app");
  await app.sees("button", "Preview cleanup");
});
