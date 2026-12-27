import type { Page } from "@playwright/test";
import { expect, openApp, test } from "./fixtures";

// The page colour of each appearance, from src/index.css.
const BACKGROUND = { Light: "rgb(243, 246, 248)", Dark: "rgb(12, 25, 31)" };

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

test("Light is the first choice on a dark desktop, and System tracks changes across restarts", async ({
  page,
}) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await openApp(page);
  const body = page.locator("body");
  await expect(radio(page, "Light")).toBeChecked();
  await expect(body).toHaveCSS("background-color", BACKGROUND.Light);
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await radio(page, "System").press("Space");
  await expect(body).toHaveCSS("background-color", BACKGROUND.Dark);
  await page.reload();
  await expect(radio(page, "System")).toBeChecked();
  await page.emulateMedia({ colorScheme: "light" });
  await expect(body).toHaveCSS("background-color", BACKGROUND.Light);
  await page.emulateMedia({ colorScheme: "dark" });
  await expect(body).toHaveCSS("background-color", BACKGROUND.Dark);
});
