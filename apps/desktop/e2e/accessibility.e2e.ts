import {
  button,
  expect,
  expectAccessible,
  list,
  openApp,
  openResultOf,
  tab,
  test,
} from "./fixtures";

test("the overview without a result", async ({ page }) => {
  await openApp(page);
  await expect(page.getByRole("list", { name: "Volumes" })).toBeVisible();
  await expectAccessible(page);
});

test("the overview with a result", async ({ page }) => {
  await openResultOf(page);
  await button(page, "Back to overview").click();
  await expect(page.getByRole("region", { name: "Last scan" })).toBeVisible();
  await expectAccessible(page);
});

test("the overview when the volumes cannot be read", async ({ page }) => {
  await openApp(page, { volumes: "error" });
  await expect(page.getByRole("alert")).toBeVisible();
  await expectAccessible(page);
});

test("a running scan", async ({ page }) => {
  await openApp(page, { scan: "600000" });
  await button(page, "Scan a folder").click();
  await expect(page.getByRole("progressbar")).toBeVisible();
  await expectAccessible(page);
});

test("a cancelled scan", async ({ page }) => {
  await openApp(page, { scan: "600000" });
  await button(page, "Scan a folder").click();
  await button(page, "Cancel").click();
  await expect(page.getByRole("heading", { level: 1, name: "Scan cancelled" })).toBeVisible();
  await expectAccessible(page);
});

test("a failed scan", async ({ page }) => {
  await openApp(page, { fail: "start_scan" });
  await button(page, "Scan a folder").click();
  await expect(page.getByRole("alert")).toBeVisible();
  await expectAccessible(page);
});

test("the folders of a result", async ({ page }) => {
  await openResultOf(page);
  await expect(list(page, "/data").getByRole("row").filter({ hasText: "ml-lab" })).toBeVisible();
  await expectAccessible(page);
});

test("the large files of a result", async ({ page }) => {
  await openResultOf(page);
  await tab(page, "Large files").click();
  await expect(page.getByRole("table", { name: "Large files" })).toContainText("holiday.mkv");
  await expectAccessible(page);
});

test("what a result says about its scan", async ({ page }) => {
  await openResultOf(page);
  await tab(page, "About this scan").click();
  await expect(page.getByRole("tabpanel", { name: "About this scan" })).toBeVisible();
  await expectAccessible(page);
});

test("a folder that cannot be shown", async ({ page }) => {
  await openResultOf(page, { fail: "get_children", code: "unknown_directory" });
  await expect(button(page, "Try again").first()).toBeVisible();
  await expect(page.getByRole("alert").first()).toContainText("Input/output error (os error 5)");
  await expectAccessible(page);
});

test("a narrow window", async ({ page }) => {
  await page.setViewportSize({ width: 400, height: 600 });
  await openResultOf(page);
  await expect(page.getByRole("group", { name: "View" })).toBeVisible();
  await expectAccessible(page);
});
