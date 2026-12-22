import { button, expect, list, openApp, openResultOf, resultHeading, test } from "./fixtures";

test("the last result opens again from the overview without a second scan", async ({ page }) => {
  await openApp(page);
  await expect(page.getByRole("list", { name: "Volumes" })).toBeVisible();

  await button(page, "Scan a folder").click();
  await expect(resultHeading(page)).toBeVisible();
  await expect(list(page, "/data")).toBeVisible();

  await button(page, "Back to overview").click();
  const last = page.getByRole("region", { name: "Last scan", exact: true });
  await expect(last).toContainText("/data");

  await last.getByRole("button", { name: "Open result" }).click();
  await expect(resultHeading(page)).toBeVisible();
  await expect(page.getByRole("progressbar")).toHaveCount(0);
  await expect(list(page, "/data")).toBeVisible();
});

test("a running scan can be cancelled", async ({ page }) => {
  await openApp(page, { scan: "600000" });
  await button(page, "Scan a folder").click();
  await expect(page.getByRole("progressbar", { name: "Scan progress" })).toBeVisible();

  await button(page, "Cancel").click();

  await expect(page.getByRole("heading", { level: 1, name: "Scan cancelled" })).toBeVisible();
  await expect(page.getByRole("progressbar")).toHaveCount(0);
});

test("an incomplete scan says what it could not read", async ({ page }) => {
  await openResultOf(page);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(/^At least /);
  await expect(list(page, "/data").getByRole("row").filter({ hasText: "private" })).toContainText(
    /at least|≥/,
  );

  await page.getByRole("tab", { name: "About this scan" }).click();
  const about = page.getByRole("tabpanel", { name: "About this scan" });
  await expect(about.getByText("/data/private")).toBeVisible();
  await expect(about.getByText("Permission denied (os error 13)")).toBeVisible();
});
