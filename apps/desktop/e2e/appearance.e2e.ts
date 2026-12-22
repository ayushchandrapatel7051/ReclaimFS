import type { Page } from "@playwright/test";
import { expect, openApp, test } from "./fixtures";

// The page colour of each appearance, from src/index.css.
const BACKGROUND = { Light: "rgb(239, 245, 244)", Dark: "rgb(11, 33, 39)" };

const radio = (page: Page, name: string) =>
  page.getByRole("group", { name: "Appearance" }).getByRole("radio", { name, exact: true });

for (const [chosen, system] of [
  ["Dark", "light"],
  ["Light", "dark"],
] as const) {
  test(`${chosen} holds on a ${system} system, also after a reload`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: system });
    await openApp(page);
    const body = page.locator("body");

    // Space works on the radio itself, however it is drawn.
    await radio(page, chosen).press("Space");
    await expect(body).toHaveCSS("background-color", BACKGROUND[chosen]);

    await page.reload();
    await expect(radio(page, chosen)).toBeChecked();
    await expect(body).toHaveCSS("background-color", BACKGROUND[chosen]);
  });
}
