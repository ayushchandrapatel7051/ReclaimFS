import type { Page } from "@playwright/test";
import {
  button,
  currentFolder,
  expect,
  highlighted,
  list,
  openResultOf,
  tab,
  test,
} from "./fixtures";

const groups = (page: Page) =>
  page.getByRole("list", { name: "Groups of files with the same content" });

/** The group that holds the text. The lists of its files are not groups. */
const group = (page: Page, text: string) =>
  groups(page).locator(":scope > li").filter({ hasText: text });

async function search(page: Page) {
  await tab(page, "Duplicates").click();
  await button(page, "Look for duplicates").click();
  await expect(groups(page)).toBeVisible();
}

test("a search leads from the question to a file in its folder", async ({ page }) => {
  await openResultOf(page);
  await search(page);
  await expect(page.getByRole("tabpanel", { name: "Duplicates" })).toContainText(
    /\d+ groups with \d+ files have the same content\. [\d.]+ GiB comes back/,
  );
  // Those that free the most come first.
  await expect(groups(page).getByRole("heading").first()).toHaveText(
    "6.1 GiB comes back 2 files, 6.1 GiB each",
  );

  await group(page, "linux-desktop.iso")
    .getByRole("button", { name: "Show linux-desktop.iso in its folder" })
    .click();
  await expect(currentFolder(page)).toHaveText("downloads");
  await expect(highlighted(list(page, "downloads"))).toContainText("linux-desktop.iso");

  await tab(page, "Duplicates").click();
  await expect(groups(page)).toBeVisible();
});

test("a search goes on while another tab is shown, and can be cancelled", async ({ page }) => {
  await openResultOf(page, { search: "600000" });
  await tab(page, "Duplicates").click();
  await button(page, "Look for duplicates").click();
  await expect(button(page, "Cancel")).toBeFocused();

  await tab(page, "Folders").click();
  await expect(list(page, "/data")).toBeVisible();
  await tab(page, "Duplicates").click();
  await expect(page.getByRole("progressbar", { name: "Search progress" })).toBeVisible();

  await button(page, "Cancel").click();
  await expect(button(page, "Look for duplicates")).toBeFocused();
  await expect(page.getByRole("progressbar")).toHaveCount(0);
});

test("another size changes what is compared", async ({ page }) => {
  await openResultOf(page);
  await search(page);
  await expect(group(page, "IMG_0001.jpg")).toHaveCount(1);

  await page.getByRole("combobox", { name: "Smallest size" }).selectOption("100 MiB");
  // Nothing happens until the user asks.
  await expect(group(page, "IMG_0001.jpg")).toHaveCount(1);
  await button(page, "Search again").click();
  await expect(group(page, "IMG_0001.jpg")).toHaveCount(0);
  await expect(groups(page)).toContainText("linux-desktop.iso");
});

test("a folder that is no longer kept changes its group", async ({ page }) => {
  await openResultOf(page, { keep: "/data/downloads" });
  await search(page);
  const installer = group(page, "linux-desktop.iso");
  await expect(installer).toContainText("All of these files have to stay.");

  await button(page, "Back to overview").click();
  await button(page, "Settings").click();
  await button(page, "Remove /data/downloads").click();
  await button(page, "Back to overview").click();
  await button(page, "Open result").click();

  await tab(page, "Duplicates").click();
  await expect(installer.getByRole("heading")).toContainText("3.7 GiB comes back");
  await expect(installer).not.toContainText("stay");
});

test("more groups are listed on request, and the place stays", async ({ page }) => {
  await openResultOf(page, { pairs: "150" });
  await search(page);
  await expect(groups(page).getByRole("heading")).toHaveCount(100);
  const more = button(page, "Show more groups");
  await more.scrollIntoViewIfNeeded();
  const before = await more.boundingBox();

  await more.click();
  await expect(groups(page).getByRole("heading")).toHaveCount(193);
  const added = groups(page).getByRole("heading").nth(100);
  await expect(added).toBeFocused();
  await expect(added).toBeInViewport();
  expect((await added.boundingBox())?.y).toBeLessThanOrEqual(before?.y ?? 0);

  // The place is the same after a look at another tab.
  const last = groups(page).getByRole("heading").nth(150);
  await last.scrollIntoViewIfNeeded();
  const place = await last.boundingBox();
  await tab(page, "Folders").click();
  await tab(page, "Duplicates").click();
  await expect(groups(page).getByRole("heading")).toHaveCount(193);
  expect(await last.boundingBox()).toEqual(place);
});
