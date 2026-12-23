import type { Page } from "@playwright/test";
import { button, expect, list, map, openApp, scanFolder, tab, test } from "./fixtures";

test.use({ viewport: { width: 400, height: 600 } });

/** Nothing reaches past the sides of the window, and nothing hides part of itself sideways. */
async function expectNothingCutOff(page: Page) {
  const cutOff = () =>
    page.evaluate(() => {
      const width = document.documentElement.clientWidth;
      const found: string[] = [];
      if (document.documentElement.scrollWidth > width) found.push("the page scrolls sideways");
      const parts =
        "h1, h2, h3, p, li, code, button, input, select, svg, " +
        "[role=tab], [role=radio], [role=combobox], [role=meter], ";
      const boxes = "[role=grid], [role=listbox], table";
      for (const element of document.querySelectorAll<HTMLElement>(parts + boxes)) {
        const { left, right, width: own } = element.getBoundingClientRect();
        // Text for screen readers only is one pixel wide.
        if (own <= 1) continue;
        const name = `${element.tagName} ${element.textContent.trim().slice(0, 40)}`;
        if (left < -0.5 || right > width + 0.5) found.push(`${name} is outside the window`);
        if (element.matches(boxes) && element.scrollWidth > element.clientWidth + 1) {
          found.push(`${name} is wider than its box`);
        }
      }
      return found;
    });
  await expect.poll(cutOff).toEqual([]);
}

test("a window of 400 by 600 shows everything", async ({ page }) => {
  await openApp(page);
  await expectNothingCutOff(page);

  await scanFolder(page);
  await expect(list(page, "/data")).toBeVisible();
  await expectNothingCutOff(page);

  await page
    .getByRole("group", { name: "View" })
    .getByRole("radio", { name: "Map" })
    .press("Space");
  await expect(map(page, "/data")).toBeVisible();
  await expectNothingCutOff(page);

  await tab(page, "Changes").click();
  await expect(page.getByRole("heading", { name: "What has grown" })).toBeVisible();
  await expectNothingCutOff(page);
  // With every group, the longest paths included.
  await page.getByRole("combobox", { name: "Compare the earlier scan" }).selectOption({ index: 8 });
  await expect(page.getByRole("heading", { name: "Large files that have moved" })).toBeVisible();
  await expectNothingCutOff(page);

  for (const name of ["Large files", "About this scan"]) {
    await tab(page, name).click();
    await expect(page.getByRole("tabpanel", { name })).toBeVisible();
    await expectNothingCutOff(page);
  }

  await tab(page, "Duplicates").click();
  await expectNothingCutOff(page);
  await button(page, "Look for duplicates").click();
  await expect(button(page, "Search again")).toBeVisible();
  await expectNothingCutOff(page);

  // The tabs stand in two rows.
  const tops = await page
    .getByRole("tab")
    .evaluateAll((tabs) => tabs.map((one) => one.getBoundingClientRect().top));
  expect(new Set(tops).size).toBe(2);

  await tab(page, "Projects").click();
  for (const name of ["web-app", "game-engine"]) await button(page, name).click();
  await expect(page.getByRole("list", { name: "Found in game-engine" })).toBeVisible();
  await expectNothingCutOff(page);

  await button(page, "Back to overview").click();
  await expect(page.getByRole("region", { name: "What can be freed" })).toBeVisible();
  await expectNothingCutOff(page);

  await button(page, "Settings").click();
  await expect(page.getByRole("list", { name: "Left out of scans" })).toBeVisible();
  await expectNothingCutOff(page);
});
