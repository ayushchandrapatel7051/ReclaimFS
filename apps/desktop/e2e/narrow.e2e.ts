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
      const parts = "h1, h2, p, button, [role=tab], [role=radio], [role=combobox], [role=meter], ";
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

  for (const name of ["Large files", "About this scan"]) {
    await tab(page, name).click();
    await expect(page.getByRole("tabpanel", { name })).toBeVisible();
    await expectNothingCutOff(page);
  }

  await button(page, "Back to overview").click();
  await expect(page.getByRole("region", { name: "Last scan" })).toBeVisible();
  await expectNothingCutOff(page);
});
