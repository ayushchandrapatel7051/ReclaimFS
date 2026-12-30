import {
  button,
  currentFolder,
  expect,
  expectAccessible,
  list,
  map,
  openApp,
  tab,
  test,
} from "./fixtures";

test("browse a mounted disk before scanning and reopen the scan afterwards", async ({ page }) => {
  await openApp(page);
  const drives = page
    .getByRole("navigation", { name: "Main" })
    .getByRole("button", { name: "Disks & drives" });
  await drives.click();
  await expect(button(page, "Scan volume /")).toBeVisible();
  await expectAccessible(page);
  await button(page, "Browse /data").click();
  await expect(currentFolder(page)).toHaveText("data");
  await expect(page.getByText("Restricted", { exact: true })).toBeVisible();
  await expectAccessible(page);
  const filter = page.getByRole("searchbox", { name: "Filter this folder" });
  await filter.fill("WEB-APP");
  await page.getByRole("button", { name: /web-app Folder/ }).click();
  await expect(filter).toHaveValue("");
  await expect(page.getByText("package.json", { exact: true })).toBeVisible();
  await expect(page.getByText(".next", { exact: true })).toHaveCount(0);
  await button(page, "Show hidden files").click();
  await expect(page.getByText(".next", { exact: true })).toBeVisible();
  await button(page, "Up one folder").click();
  await page.getByRole("button", { name: /cache Folder/ }).click();
  await button(page, "Next").click();
  await expect(page.getByText("101–200")).toBeVisible();
  await filter.fill("index.db");
  await expect(page.getByText("index.db", { exact: true })).toBeVisible();
  await expect(button(page, "Folders")).toBeDisabled();
  await button(page, "Scan volume").click();
  await expect(page.getByRole("heading", { name: "Disk usage", exact: true })).toBeVisible();
  await expect(list(page, "/data")).toBeVisible();
  await expect(map(page, "/data")).toBeVisible();
  await expect(page.getByText("3.0 GiB", { exact: true })).toBeVisible();
  await expectAccessible(page);
  await page.getByRole("button", { name: /could not be read/ }).click();
  await expect(tab(page, "About this scan")).toHaveAttribute("aria-selected", "true");
  await button(page, "Browse").click();
  await expect(currentFolder(page)).toHaveText("data");
  await drives.click();
  await button(page, "Open result").click();
  await expect(list(page, "/data")).toBeVisible();

  await page.setViewportSize({ width: 400, height: 600 });
  const path = page.locator("main p[title='/data']");
  await expect(path).toBeVisible();
  expect(await path.evaluate((p) => p.scrollWidth <= p.clientWidth)).toBe(true);
  const appearance = page.getByText("System", { exact: true });
  const heading = page.getByRole("heading", { name: "Disk usage", exact: true });
  expect(await appearance.evaluate((label) => label.getBoundingClientRect().bottom)).toBeLessThan(
    await heading.evaluate((title) => title.getBoundingClientRect().top),
  );
});

test("changing volumes reports an unavailable mount and leaves a way back", async ({ page }) => {
  await page.setViewportSize({ width: 400, height: 600 });
  await openApp(page);
  const drives = page
    .getByRole("navigation", { name: "Main" })
    .getByRole("button", { name: "Disks & drives" });
  await drives.click();
  await button(page, "Browse /data").click();
  await page.getByRole("button", { name: /usb-drive Volume/ }).click();
  await expect(page.getByRole("alert")).toContainText("Permission denied");
  await expect(button(page, "Try again")).toBeVisible();
  await drives.click();
  await expect(button(page, "Scan volume /data")).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(400);
});

test("cancel a volume scan and go back to the drives", async ({ page }) => {
  await openApp(page, { scan: "600000" });
  await button(page, "Disks & drives").click();
  await button(page, "Scan volume /data").click();
  await expect(page.getByRole("heading", { name: "Scanning volume…" })).toBeVisible();
  await button(page, "Cancel").click();
  await button(page, "Back to drives").click();
  await expect(button(page, "Browse /data")).toBeVisible();
  await expect(button(page, "Open result")).toHaveCount(0);
});

test("one physical disk has a unified map, partition navigation and no virtual or unrelated drives", async ({
  page,
}) => {
  await openApp(page);
  await button(page, "Disks & drives").click();
  await button(page, "Scan entire disk sda").click();
  await expect(page.getByRole("heading", { name: "Entire disk · sda" })).toBeVisible();
  await expect(page.getByText(/2 of 2 partitions scanned/)).toBeVisible();
  await expect(map(page, "sda")).toBeVisible();
  await expect(page.getByRole("button", { name: /^Open partition \/data / })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Open partition \/data\/usb-drive/ })).toHaveCount(
    0,
  );
  await expectAccessible(page);
  await page.getByRole("button", { name: /^Open partition \/ / }).click();
  await expect(list(page, "/")).toBeVisible();
  await expect(button(page, "Open partition proc")).toHaveCount(0);
  await button(page, "Open partition data").click();
  await expect(list(page, "/data")).toBeVisible();
  await expect(map(page, "/data")).toBeVisible();
  await button(page, "Open ml-lab").click();
  await expect(list(page, "ml-lab")).toBeVisible();
  await button(page, "All partitions").click();
  await map(page, "sda").press("Home");
  await map(page, "sda").press("Enter");
  await expect(list(page, "/data")).toBeVisible();
  await button(page, "Back to entire disk").click();
  await expect(map(page, "sda")).toBeVisible();
  await button(page, "Back to Disks & drives").click();
  await button(page, "Open result").click();
  await expect(map(page, "sda")).toBeVisible();
});

test("Back retraces folders and mount jumps before leaving the disk result", async ({ page }) => {
  await openApp(page);
  await button(page, "Disks & drives").click();
  await button(page, "Scan entire disk sda").click();
  await page.getByRole("button", { name: /^Open partition \/ / }).click();
  await button(page, "Open partition data").click();
  await button(page, "Open ml-lab").click();
  await expect(list(page, "ml-lab")).toBeVisible();
  await button(page, "Back").click();
  await expect(list(page, "/data")).toBeVisible();
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(list(page, "/")).toBeVisible();
  await page.keyboard.press("Backspace");
  await expect(map(page, "sda")).toBeVisible();
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(button(page, "Open result")).toBeVisible();
});

test("a volume scan offers a live browser at a local mount boundary", async ({ page }) => {
  await openApp(page);
  await button(page, "Disks & drives").click();
  await button(page, "Scan volume /").click();
  await expect(list(page, "/")).toBeVisible();
  await expect(button(page, "Browse volume proc")).toHaveCount(0);
  await button(page, "Browse volume data").click();
  await expect(currentFolder(page)).toHaveText("data");
  await expect(page.getByText("Browse disk", { exact: true })).toBeVisible();
});

test("a whole disk scan can be cancelled from a narrow window", async ({ page }) => {
  await page.setViewportSize({ width: 400, height: 600 });
  await openApp(page, { scan: "600000" });
  await button(page, "Disks & drives").click();
  await button(page, "Scan entire disk sda").click();
  await expect(page.getByRole("heading", { name: "Scanning entire disk…" })).toBeVisible();
  await button(page, "Cancel").click();
  await button(page, "Back to drives").click();
  await expect(button(page, "Open result")).toHaveCount(0);
  await expect(button(page, "Scan entire disk sda")).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(400);
});

test("all analysis tabs cover the disk and return to the correct partition", async ({ page }) => {
  await openApp(page);
  await button(page, "Disks & drives").click();
  await button(page, "Scan entire disk sda").click();
  await expect(page.getByRole("tab")).toHaveCount(6);
  await expect(tab(page, "Folders")).toHaveAttribute("aria-selected", "true");

  await page.getByRole("button", { name: /^Open partition \/data / }).click();
  await tab(page, "Large files").click();
  await expect(button(page, "Show qwen-7b-q5.gguf in its folder")).toBeVisible();
  await button(page, "Show tool in its folder").click();
  await expect(list(page, "usr")).toBeVisible();
  await expect(page.getByRole("heading", { name: "/", exact: true })).toBeVisible();
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(tab(page, "Large files")).toHaveAttribute("aria-selected", "true");

  await tab(page, "Projects").click();
  await button(page, "web-app").click();
  await expect(page.getByRole("checkbox")).toHaveCount(0);
  await page
    .getByRole("list", { name: "Found in web-app" })
    .getByRole("button", { name: "Show contents" })
    .first()
    .click();
  await expect(page.getByRole("heading", { name: "/data", exact: true })).toBeVisible();

  await tab(page, "Duplicates").click();
  await button(page, "Look for duplicates").click();
  const group = page
    .getByRole("list", { name: "Groups of files with the same content" })
    .locator(":scope > li")
    .filter({ hasText: "spare.bin" });
  await expect(group).toContainText("embedder.safetensors");
  await expect(page.getByRole("checkbox")).toHaveCount(0);
  await expect(button(page, "Keep only this one")).toHaveCount(0);
  await button(page, "Show spare.bin in its folder").click();
  await expect(list(page, "/")).toBeVisible();

  await tab(page, "Changes").click();
  await expect(page.getByRole("heading", { name: "Earlier scans" })).toBeVisible();
  await expect(page.getByRole("combobox", { name: "Compare the earlier scan" })).toBeVisible();
  await tab(page, "About this scan").click();
  const partitions = page.getByRole("region", { name: "Mounted partitions" });
  await expect(partitions).toContainText("/data");
  await expect(partitions.getByText("/", { exact: true })).toBeVisible();
  await button(page, "Disks & drives").click();
  await button(page, "Large files").click();
  await expect(button(page, "Show tool in its folder")).toBeVisible();
});

test("a first disk scan keeps tabs on a narrow screen and explains how to compare", async ({
  page,
}) => {
  await page.setViewportSize({ width: 400, height: 600 });
  await openApp(page, { earlier: "0" });
  await button(page, "Disks & drives").click();
  await button(page, "Scan entire disk sda").click();
  await expect(page.getByRole("tab")).toHaveCount(6);
  await tab(page, "Changes").click();
  await expect(
    page.getByText(/Scan this disk again with the same mounted partitions/),
  ).toBeVisible();
  await button(page, "Back to entire disk").click();
  await page.getByRole("button", { name: /^Open partition \/data / }).click();
  await expect(list(page, "/data")).toBeVisible();
  await list(page, "/data").dispatchEvent("mouseup", { button: 3 });
  await expect(map(page, "sda")).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(400);
  await button(page, "Scan entire disk again").click();
  await tab(page, "Changes").click();
  await expect(page.getByRole("heading", { name: "Space over time" })).toBeVisible();
});
