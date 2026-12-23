import type { Page } from "@playwright/test";
import { button, expect, expectAccessible, openApp, tabTo, test } from "./fixtures";

const leftOut = (page: Page) => page.getByRole("list", { name: "Left out of scans" });

const nameField = (page: Page) => page.getByRole("textbox", { name: "Leave out by name" });

test("a name is left out of scans until it is removed again", async ({ page }) => {
  await openApp(page);
  await button(page, "Settings").click();

  await nameField(page).fill("*.log");
  await page.keyboard.press("Enter");
  await expect(leftOut(page)).toContainText("*.log");
  await expect(nameField(page)).toHaveValue("");

  await button(page, "Remove *.iso").click();
  await expect(leftOut(page)).not.toContainText("*.iso");
  // The focus moves to the entry that took the place.
  await expect(button(page, "Remove *.log")).toBeFocused();

  await button(page, "Back to overview").click();
  await expect(button(page, "Settings")).toBeFocused();
  await button(page, "Settings").click();
  await expect(leftOut(page)).toContainText("*.log");
});

test("a name that cannot be left out says why and can be corrected", async ({ page }) => {
  await openApp(page);
  await button(page, "Settings").click();
  await nameField(page).fill("photos/old");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toContainText("cannot be left out");
  await expect(nameField(page)).toBeFocused();
  await expect(nameField(page)).toHaveValue("photos/old");

  await nameField(page).fill("old");
  await page.keyboard.press("Enter");
  await expect(leftOut(page)).toContainText("old");
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("a folder is chosen in the dialog of the system", async ({ page }) => {
  await openApp(page);
  await button(page, "Settings").click();
  await button(page, "Add a folder…").click();
  await expect(leftOut(page)).toContainText("/data/photos");
});

test("whether scans are remembered is switched with the keyboard and stays", async ({ page }) => {
  await openApp(page);
  await button(page, "Settings").click();
  const remember = page.getByRole("checkbox", {
    name: "Remember scans to see later what has grown",
  });
  await expect(remember).toBeChecked();
  await expectAccessible(page);

  await tabTo(page, remember);
  await page.keyboard.press("Space");
  await expect(remember).not.toBeChecked();
  await expect(remember).toBeFocused();

  await button(page, "Back to overview").click();
  await button(page, "Settings").click();
  await expect(remember).not.toBeChecked();
});
