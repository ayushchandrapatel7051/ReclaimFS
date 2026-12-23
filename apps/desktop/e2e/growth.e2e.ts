import {
  button,
  expect,
  expectAccessible,
  openApp,
  openResultOf,
  resultHeading,
  tab,
  tabTo,
  test,
} from "./fixtures";

test("the growth since the earlier scan is on the overview and leads to the changes", async ({
  page,
}) => {
  await openResultOf(page);
  await button(page, "Back to overview").click();

  const changed = page.getByRole("region", { name: "What has changed" });
  await expect(changed).toContainText(/more than on \d+ Dec 2026/);
  await expect(changed.getByRole("list", { name: "What grew most" })).toBeVisible();
  await expect(page.getByRole("list", { name: "Largest suggestions" })).toBeVisible();
  await expectAccessible(page);

  await changed.getByRole("button", { name: "Show changes" }).click();
  await expect(tab(page, "Changes")).toHaveAttribute("aria-selected", "true");
});

test("a folder scanned before is scanned again with the keyboard", async ({ page }) => {
  await openApp(page, { folders: "6" });
  const folders = page.getByRole("list", { name: "Scanned before" });
  await expect(folders.getByRole("listitem")).toHaveCount(5);
  await expectAccessible(page);

  await tabTo(page, button(page, "Scan again: /data/ml-lab"));
  await page.keyboard.press("Enter");
  await expect(resultHeading(page)).toBeVisible();
});

test("the folders scanned before fit a narrow window, after the volumes", async ({ page }) => {
  await page.setViewportSize({ width: 400, height: 600 });
  await openApp(page, { folders: "6" });
  const folders = page.getByRole("list", { name: "Scanned before" });
  await expect(folders).toBeVisible();
  const volumes = await page.getByRole("list", { name: "Volumes" }).boundingBox();
  expect((await folders.boundingBox())?.y).toBeGreaterThan(volumes?.y ?? Infinity);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(400);
});
