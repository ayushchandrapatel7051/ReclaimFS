import type { Page } from "@playwright/test";
import { button, currentFolder, expect, openResultOf, tab, tabTo, test } from "./fixtures";

const projects = (page: Page) => page.getByRole("table", { name: "Projects" });

const project = (page: Page, name: string) =>
  projects(page)
    .getByRole("row")
    .filter({ has: button(page, name) });

const found = (page: Page, name: string) =>
  page
    .getByRole("list", { name: "Found in web-app" })
    .getByRole("listitem")
    .filter({ has: page.getByRole("heading", { name, exact: true }) });

test("a project shows what was found in it and leads to the folder", async ({ page }) => {
  await openResultOf(page);
  await tab(page, "Projects").click();
  await expect(page.getByRole("tabpanel", { name: "Projects" })).toContainText(
    "can be freed at low risk",
  );

  await button(page, "web-app").click();
  const packages = found(page, "npm packages");
  await expect(packages).toContainText("Low risk");
  await expect(packages).toContainText("npm ci");

  await packages.getByRole("button", { name: "Show contents" }).click();
  await expect(tab(page, "Folders")).toHaveAttribute("aria-selected", "true");
  await expect(currentFolder(page)).toHaveText("node_modules");
});

test("a project with uncommitted changes offers nothing", async ({ page }) => {
  await openResultOf(page);
  await tab(page, "Projects").click();
  await expect(project(page, "ml-lab")).toContainText("3 uncommitted changes");
  await expect(project(page, "ml-lab")).toContainText("nothing");
});

test("a kept project offers nothing until it is taken off the list in the settings", async ({
  page,
}) => {
  await openResultOf(page);
  await tab(page, "Projects").click();
  await expect(project(page, "web-app")).not.toContainText("nothing");

  await button(page, "web-app").click();
  await button(page, "Never suggest anything in it").click();
  await expect(project(page, "web-app")).toContainText("Kept");
  await expect(project(page, "web-app")).toContainText("nothing");
  await expect(button(page, "Allow suggestions again")).toBeFocused();

  await button(page, "Back to overview").click();
  await button(page, "Settings").click();
  await expect(page.getByRole("list", { name: "Kept folders" })).toContainText("/data/web-app");
  await button(page, "Remove /data/web-app").click();
  await expect(page.getByRole("list", { name: "Kept folders" })).toHaveCount(0);

  await button(page, "Back to overview").click();
  await button(page, "Show all projects").click();
  await expect(project(page, "web-app")).not.toContainText("nothing");
});

test("the overview says what the space is used for and leads to the projects", async ({ page }) => {
  await openResultOf(page);
  await button(page, "Back to overview").click();
  const uses = page.getByRole("region", { name: "What the space is used for" });
  await expect(uses.getByRole("listitem").filter({ hasText: "Development" })).toContainText(
    "can be freed",
  );

  await button(page, "Show all projects").click();
  await expect(page.getByRole("heading", { name: "Projects", level: 1 })).toBeVisible();
  await expect(tab(page, "Projects")).toHaveAttribute("aria-selected", "true");
  await expect(projects(page)).toBeVisible();
});

test("the keyboard opens a project and what was found in it", async ({ page }) => {
  await openResultOf(page);
  await tabTo(page, tab(page, "Folders"));
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await expect(projects(page)).toBeVisible();

  await tabTo(page, button(page, "web-app"));
  await page.keyboard.press("Enter");
  await expect(button(page, "web-app")).toHaveAttribute("aria-expanded", "true");
  await tabTo(page, found(page, "npm packages").getByRole("button", { name: "Show contents" }));
  await page.keyboard.press("Enter");
  await expect(currentFolder(page)).toHaveText("node_modules");
});
