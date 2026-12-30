import type { Page } from "@playwright/test";
import { button, expect, list, openApp, openResultOf, row, tab, test } from "./fixtures";

/**
 * WebKitGTK lays its scroll bars over the content, 21 pixels wide, and they take the clicks there.
 * This browser does neither, so the test measures where a scroll bar would be.
 */
async function expectButtonsFree(page: Page) {
  const { free, covered } = await page.evaluate(() => {
    const thickness = 21;
    const free: string[] = [];
    const covered: string[] = [];
    for (const button of document.querySelectorAll("button")) {
      if (!button.checkVisibility({ visibilityProperty: true })) continue;
      let area = button.parentElement;
      while (area && !/auto|scroll/.test(getComputedStyle(area).overflowY)) {
        area = area.parentElement;
      }
      if (!area) continue;
      const box = button.getBoundingClientRect();
      const { right, bottom } = area.getBoundingClientRect();
      const under =
        right - box.right < thickness ||
        (area.scrollWidth > area.clientWidth && bottom - box.bottom < thickness);
      const hidden = getComputedStyle(area).scrollbarWidth === "none";
      (under && !hidden ? covered : free).push(button.ariaLabel ?? button.innerText);
    }
    return { free, covered };
  });
  expect(covered, "buttons under a scroll bar").toEqual([]);
  expect(free, "buttons in a part that scrolls").not.toEqual([]);
}

for (const width of [1000, 400]) {
  test(`the disk browser keeps buttons clear of scroll bars at ${String(width)} pixels`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: 600 });
    await openApp(page);
    await button(page, "Disks & drives").click();
    await button(page, "Browse /data").click();
    await expect(page.getByRole("button", { name: /web-app Folder/ })).toBeVisible();
    await expectButtonsFree(page);
  });

  test(`no scroll bar covers a button in a window ${String(width)} wide`, async ({ page }) => {
    await page.setViewportSize({ width, height: 600 });
    await openResultOf(page);
    await expect(list(page, "/data")).toBeVisible();
    await expectButtonsFree(page);

    await row(page, list(page, "/data"), "ml-lab").dblclick();
    await row(page, list(page, "ml-lab"), "models").dblclick();
    await row(page, list(page, "models"), "checkpoints").dblclick();
    await expect(list(page, "checkpoints")).toBeVisible();
    await expectButtonsFree(page);

    await tab(page, "Changes").click();
    await expect(page.getByRole("heading", { name: "What has grown" })).toBeVisible();
    await expectButtonsFree(page);

    await tab(page, "Large files").click();
    await expect(page.getByRole("table", { name: "Large files" })).toBeVisible();
    await expectButtonsFree(page);

    await tab(page, "Duplicates").click();
    await button(page, "Look for duplicates").click();
    await expect(button(page, "Search again")).toBeVisible();
    await expectButtonsFree(page);

    await tab(page, "Projects").click();
    await button(page, "web-app").click();
    await expect(page.getByRole("list", { name: "Found in web-app" })).toBeVisible();
    await expectButtonsFree(page);
  });
}

test("the mouse wheel moves a long path", async ({ page }) => {
  await page.setViewportSize({ width: 400, height: 600 });
  await openResultOf(page);
  await row(page, list(page, "/data"), "ml-lab").dblclick();
  await row(page, list(page, "ml-lab"), "models").dblclick();
  await row(page, list(page, "models"), "checkpoints").dblclick();
  await expect(list(page, "checkpoints")).toBeVisible();

  const first = page
    .getByRole("navigation", { name: "Folder path" })
    .getByRole("button", { name: "data" });
  await expect(first).not.toBeInViewport({ ratio: 1 });
  await page.getByRole("navigation", { name: "Folder path" }).hover();
  await page.mouse.wheel(0, -500);
  await expect(first).toBeInViewport({ ratio: 1 });
});

for (const name of [
  "Folders",
  "Changes",
  "Projects",
  "Large files",
  "Duplicates",
  "About this scan",
]) {
  test(`the page itself never scrolls with ${name} open`, async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 600 });
    await openResultOf(page, { pairs: "40" });
    await tab(page, name).click();
    if (name === "Duplicates") {
      await button(page, "Look for duplicates").click();
      await expect(button(page, "Search again")).toBeVisible();
    }
    if (name === "Changes") {
      await expect(page.getByRole("heading", { name: "Earlier scans" })).toBeVisible();
    }
    if (name === "Projects") {
      await button(page, "web-app").click();
      await expect(page.getByRole("list", { name: "Found in web-app" })).toBeVisible();
    }
    // Text that is only for screen readers can stick out of a list that scrolls, and then the wheel
    // moves the whole page out of the window.
    const excess = await page.evaluate(() => {
      const { scrollHeight, clientHeight } = document.documentElement;
      return scrollHeight - clientHeight;
    });
    expect(excess, "pixels below the window").toBe(0);
  });
}
