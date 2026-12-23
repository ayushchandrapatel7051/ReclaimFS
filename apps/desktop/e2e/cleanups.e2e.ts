import type { Page } from "@playwright/test";
import { button, expect, expectAccessible, openApp, openResultOf, tabTo, test } from "./fixtures";

const inTrash = (page: Page) => page.getByRole("list", { name: "In the trash" });
const history = (page: Page) => page.getByRole("list", { name: "History" });
const box = (page: Page, name: string | RegExp) => page.getByRole("checkbox", { name });
const all = (page: Page) => box(page, /^Select all/);
const dialog = (page: Page) => page.getByRole("dialog");
/** The button of the dialog that acts. */
const agree = (page: Page) => dialog(page).getByRole("button", { name: /^(Move|Put|Remove)\b/ });

async function openCleanups(page: Page, parameters: Record<string, string> = { cleaned: "3" }) {
  await openApp(page, parameters);
  await button(page, "Cleanups").click();
  await expect(page.getByRole("heading", { level: 1, name: "Cleanups" })).toBeFocused();
}

/** Leaves the dialog. It cannot be left while something runs. */
async function leave(page: Page) {
  await expect(async () => {
    await page.keyboard.press("Escape");
    await expect(dialog(page)).toBeHidden({ timeout: 500 });
  }).toPass();
}

test("something in the trash is put back", async ({ page }) => {
  await openCleanups(page);
  await expect(page.getByRole("main")).toContainText("2.0 GiB is in the trash.");
  await box(page, "Select Build cache").click();
  await button(page, "Put back").click();
  await expect(dialog(page)).toContainText("/data/old-shop/.cache");
  await agree(page).click();
  await leave(page);

  await expect(history(page).getByRole("listitem").filter({ hasText: "old-shop" })).toContainText(
    "Put back.",
  );
  await expect(page.getByText("Nothing that ReclaimFS moved is in the trash now.")).toBeVisible();
  await expect(page.getByRole("heading", { level: 1 })).toBeFocused();
});

test("something in the trash is removed for good, and only after a preview", async ({ page }) => {
  await openCleanups(page);
  await all(page).click();
  await button(page, "Remove for good").click();
  await expect(dialog(page)).toContainText("/data/old-shop/.cache");
  await leave(page);
  // Nothing happened, and the selection is still there.
  await expect(all(page)).toBeChecked();

  await button(page, "Remove for good").click();
  await agree(page).click();
  await leave(page);
  await expect(history(page).getByRole("listitem").filter({ hasText: "old-shop" })).toContainText(
    "Removed for good.",
  );
  await expect(inTrash(page)).toHaveCount(0);
});

test("the overview says what is still in the trash and leads there", async ({ page }) => {
  await openApp(page, { cleaned: "3" });
  await expect(page.getByText(/that you cleaned up is in the trash/)).toContainText("2.0 GiB");
  await expectAccessible(page);
  await button(page, "Show what is in the trash").click();
  await expect(inTrash(page)).toBeVisible();
});

test("the overview says nothing about an empty trash", async ({ page }) => {
  await openResultOf(page);
  await button(page, "Back to overview").click();
  await expect(page.getByRole("region", { name: "What can be freed" })).toBeVisible();
  await expect(page.getByText(/is in the trash/)).toHaveCount(0);
});

test("the keyboard alone puts something back", async ({ page }) => {
  await openApp(page, { cleaned: "3" });
  await tabTo(page, button(page, "Cleanups"));
  await page.keyboard.press("Enter");
  await tabTo(page, box(page, "Select Build cache"));
  await page.keyboard.press("Space");
  await tabTo(page, button(page, "Put back"));
  await page.keyboard.press("Enter");
  await tabTo(page, agree(page));
  await page.keyboard.press("Enter");
  await leave(page);
  await expect(history(page)).toContainText("/data/old-shop/.cache");
});

test("a thousand items are listed in parts", async ({ page }) => {
  await openCleanups(page, { cleaned: "1000" });
  const items = inTrash(page).getByRole("listitem");
  await expect(items).toHaveCount(100);
  await button(page, "Show 100 more").click();
  await expect(items).toHaveCount(200);
  await expect(items.nth(100)).toBeFocused();
  await expect(items.nth(100)).toBeInViewport();

  // The buttons stay in view, however far down the list is.
  await items.nth(150).scrollIntoViewIfNeeded();
  await expect(button(page, "Put back")).toBeInViewport();
  await all(page).click();
  await expect(page.getByText("998 selected")).toBeVisible();
});

test("the page is accessible with a history", async ({ page }) => {
  await openCleanups(page);
  await all(page).click();
  await expectAccessible(page);
});

test("the page is accessible while it is empty", async ({ page }) => {
  await openCleanups(page, {});
  await expect(page.getByText(/Nothing has been cleaned up yet/)).toBeVisible();
  await expectAccessible(page);
});

test("the page is accessible after a failure", async ({ page }) => {
  await openCleanups(page, { fail: "get_cleanup_history" });
  await expect(button(page, "Try again")).toBeVisible();
  await expectAccessible(page);
});

test("a window of 400 by 600 shows the whole page", async ({ page }) => {
  await page.setViewportSize({ width: 400, height: 600 });
  await openCleanups(page);
  await expect(button(page, "Remove for good")).toBeInViewport();
  const width = () => page.evaluate(() => document.documentElement.scrollWidth);
  expect(await width()).toBeLessThanOrEqual(400);
});
