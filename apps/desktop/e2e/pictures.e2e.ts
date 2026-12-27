import path from "node:path";
import type { Page } from "@playwright/test";
import { button, expect, map, openApp, scanFolder, tab, test } from "./fixtures";

/**
 * Takes the pictures of the README and the guide, all from the invented disk of src/test. They are only
 * taken when asked for, so that a test run changes no file:
 *
 *     PICTURES=1 npx playwright test pictures
 */
const FOLDER = path.join(import.meta.dirname, "../../../docs/images");

test.skip(!process.env.PICTURES, "Run with PICTURES=1 to take the pictures again");

// The same date on every run, so that the pictures only change when the app does.
const NOW = new Date("2026-12-22T12:00:00Z");

async function take(page: Page, name: string) {
  // The focus ring and the pointer would look like part of the picture.
  await page.mouse.move(0, 0);
  await page.evaluate(() => {
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
  });
  await page.screenshot({ path: path.join(FOLDER, `${name}.png`), animations: "disabled" });
}

for (const colorScheme of ["light", "dark"] as const) {
  test(`pictures, ${colorScheme}`, async ({ page }) => {
    await page.setViewportSize({ width: 1360, height: 940 });
    await page.emulateMedia({ colorScheme });
    await page.clock.setFixedTime(NOW);
    await openApp(page);
    await page
      .getByRole("radio", { name: colorScheme === "dark" ? "Dark" : "Light" })
      .press("Space");
    await scanFolder(page);

    await expect(map(page, "/data")).toBeVisible();
    await expect(page.getByText("Drawing the map…")).toBeHidden();
    await take(page, `folders-${colorScheme}`);

    await button(page, "Back to overview").click();
    await expect(page.getByRole("heading", { name: "What can be freed" })).toBeVisible();
    await expect(page.getByText("Looking for the largest files…")).toBeHidden();
    await take(page, `overview-${colorScheme}`);

    await button(page, "Open result").click();
    await tab(page, "Projects").click();
    await expect(page.getByRole("table", { name: "Projects" })).toBeVisible();
    await button(page, "web-app").click();
    await take(page, `projects-${colorScheme}`);

    await page.getByRole("checkbox", { name: /^Select everything of low risk: / }).click();
    await button(page, "Preview cleanup").click();
    await expect(page.getByRole("button", { name: /to the trash$/ })).toBeVisible();
    await take(page, `preview-${colorScheme}`);
  });
}
