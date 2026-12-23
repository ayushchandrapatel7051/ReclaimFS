import type { Page } from "@playwright/test";
import {
  arrowTo,
  currentFolder,
  expect,
  expectAccessible,
  list,
  map,
  openResultOf,
  row,
  rows,
  tabTo,
  test,
} from "./fixtures";

const choice = (page: Page) => page.getByRole("combobox", { name: "Compare with" });
const changeHeader = (page: Page) => page.getByRole("columnheader", { name: "Change" });
const legend = (page: Page) => page.getByRole("list", { name: "Colours of the map" });

/** The scan of a week ago, which the invented disk has grown a lot since. */
const WEEK_AGO = { index: 7 };

test("a chosen scan adds a column and a legend, and ends with them", async ({ page }) => {
  await openResultOf(page);
  const grid = list(page, "/data");

  await choice(page).selectOption(WEEK_AGO);
  await expect(changeHeader(page)).toHaveAttribute("aria-sort", "descending");
  await expect(rows(page, grid).first()).toContainText("holiday.mkv");
  await expect(row(page, grid, "holiday.mkv")).toContainText("New");
  await expect(legend(page)).toContainText("New or small before");

  await changeHeader(page).getByRole("button").click();
  await expect(changeHeader(page)).toHaveAttribute("aria-sort", "ascending");
  await expect(rows(page, grid).first()).toContainText("backups");

  await choice(page).selectOption("Nothing");
  await expect(changeHeader(page)).toBeHidden();
  await expect(legend(page)).toBeHidden();
  await expect(grid.getByRole("columnheader", { name: "Size" })).toHaveAttribute(
    "aria-sort",
    "descending",
  );
});

test("everything works with the keyboard", async ({ page }) => {
  await openResultOf(page);
  await tabTo(page, choice(page));
  // A closed select takes the arrow keys.
  await page.keyboard.press("ArrowDown");
  await expect(changeHeader(page)).toBeVisible();

  await tabTo(page, list(page, "/data"));
  await arrowTo(page, list(page, "/data"), "ml-lab");
  await page.keyboard.press("Enter");
  const grown = list(page, "ml-lab");
  await expect(currentFolder(page)).toHaveText("ml-lab");
  await expect(changeHeader(page)).toBeVisible();
  await expect(rows(page, grown).first()).toContainText("+");

  await tabTo(page, map(page, "ml-lab"));
  await page.keyboard.press("Home");
  await expect(map(page, "ml-lab").getByRole("option")).toContainText("since");
});

test("the narrow list shows the change and keeps room for the names", async ({ page }) => {
  await page.setViewportSize({ width: 400, height: 600 });
  await openResultOf(page);
  await choice(page).selectOption(WEEK_AGO);

  await expect(changeHeader(page)).toBeInViewport();
  const name = row(page, list(page, "/data"), "downloads").getByTitle("downloads");
  expect((await name.boundingBox())?.width).toBeGreaterThan(60);
  expect(
    await list(page, "/data").evaluate((grid) => grid.scrollWidth - grid.clientWidth),
  ).toBeLessThanOrEqual(0);
});

test("comparing is accessible", async ({ page }) => {
  await openResultOf(page);
  await choice(page).selectOption(WEEK_AGO);
  await expect(legend(page)).toBeVisible();
  await expect(changeHeader(page)).toBeVisible();

  await expectAccessible(page);
});
