import {
  button,
  expect,
  expectAccessible,
  list,
  map,
  openApp,
  openResultOf,
  tab,
  test,
} from "./fixtures";

test("Home shows the measured volume and opens a tab of the last scan", async ({ page }) => {
  await openApp(page);
  await expect(button(page, "Projects")).toBeDisabled();
  await button(page, "Scan a folder").click();
  await expect(tab(page, "Folders")).toBeVisible();
  await button(page, "Home").click();
  const scan = page.getByRole("region", { name: "Last scan", exact: true });
  await expect(scan).toContainText("156.2 GiB available");
  await expect(scan).toContainText("34%");
  await expect(scan).toContainText("Partial scan");
  await button(page, "Projects").click();
  await expect(tab(page, "Projects")).toHaveAttribute("aria-selected", "true");
  await tab(page, "Projects").press("ArrowDown");
  await expect(tab(page, "Large files")).toBeFocused();
  await expect(page.getByRole("table", { name: "Large files" })).toBeVisible();
});

test("Split view adapts to a narrow window and retains the open folder", async ({ page }) => {
  await openResultOf(page);
  const choice = (name: string) =>
    page.getByRole("group", { name: "View" }).getByRole("radio", { name, exact: true });
  await expect(choice("Split")).toBeChecked();
  await list(page, "/data").getByRole("button", { name: "Open ml-lab" }).click();
  await expect(map(page, "ml-lab")).toBeVisible();
  await page.setViewportSize({ width: 400, height: 660 });
  await expect(choice("Split")).toHaveCount(0);
  await expect(choice("List")).toBeChecked();
  await expect(map(page, "ml-lab")).toBeHidden();
  await page.setViewportSize({ width: 1100, height: 760 });
  await expect(choice("Split")).toBeChecked();
  await choice("Map").press("Space");
  await expect(map(page, "ml-lab")).toBeVisible();
  await expect(list(page, "ml-lab")).toBeHidden();
  await choice("List").press("Space");
  await expect(list(page, "ml-lab")).toBeVisible();
  await expect(map(page, "ml-lab")).toBeHidden();
});

test("the recovery plan copies only the rebuild command and leaves cleanup unselected", async ({
  page,
}) => {
  await openResultOf(page);
  await tab(page, "Projects").click();
  await button(page, "web-app").click();
  const item = page
    .getByRole("list", { name: "Found in web-app" })
    .getByRole("listitem")
    .filter({ has: page.getByRole("heading", { name: "npm packages" }) });
  await item.getByText("Recovery plan", { exact: true }).click();
  await expect(item).toContainText("/data/web-app/node_modules");
  await expect(item).toContainText("cannot recover files you added or edited by hand");
  await page.evaluate(() => {
    Object.defineProperty(navigator, "clipboard", {
      value: {
        writeText: (text: string) => {
          document.body.dataset.copied = text;
          return Promise.resolve();
        },
      },
    });
  });
  await item.getByRole("button", { name: "Copy command" }).click();
  await expect(item).toContainText("Command copied.");
  await expect(page.locator("body")).toHaveAttribute("data-copied", "npm ci");
  await expect(button(page, "Preview cleanup")).toHaveCount(0);
  await expectAccessible(page);
});
