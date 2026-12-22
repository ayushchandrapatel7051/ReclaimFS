import {
  arrowTo,
  currentFolder,
  expect,
  highlighted,
  list,
  openResultOf,
  row,
  rows,
  tabTo,
  test,
} from "./fixtures";

// The first item of the invented disk in each order.
const COLUMNS = [
  { name: "Name", ascending: "backups", descending: "Übersicht & 写真" },
  { name: "Size", ascending: "current", descending: "ml-lab" },
  { name: "Files", ascending: "current", descending: "web-app" },
  { name: "Changed", ascending: "holiday.mkv", descending: "backups" },
] as const;

test("every column sorts in both directions", async ({ page }) => {
  // A narrow list leaves out the last columns.
  await page.setViewportSize({ width: 1920, height: 900 });
  await openResultOf(page);
  const grid = list(page, "/data");

  for (const column of COLUMNS) {
    const header = grid.getByRole("columnheader", { name: column.name });
    const seen = new Set<string>();
    for (let press = 0; press < 2; press += 1) {
      const before = await header.getAttribute("aria-sort");
      await header.getByRole("button").click();
      await expect(header).toHaveAttribute("aria-sort", /^(ascending|descending)$/);
      await expect(header).not.toHaveAttribute("aria-sort", before ?? "none");
      const direction =
        (await header.getAttribute("aria-sort")) === "ascending" ? "ascending" : "descending";
      seen.add(direction);
      await expect(rows(page, grid).first()).toContainText(column[direction]);
    }
    expect([...seen].sort()).toEqual(["ascending", "descending"]);
  }
});

test("a double click opens a folder, and the path bar leads back", async ({ page }) => {
  await openResultOf(page);

  await row(page, list(page, "/data"), "ml-lab").dblclick();
  await expect(list(page, "ml-lab")).toBeVisible();
  await expect(currentFolder(page)).toHaveText("ml-lab");

  await page
    .getByRole("navigation", { name: "Folder path" })
    .getByRole("button", { name: "data" })
    .click();
  await expect(list(page, "/data")).toBeVisible();
});

test("Enter opens a folder, and Backspace goes back to where it was", async ({ page }) => {
  await openResultOf(page);
  await tabTo(page, list(page, "/data"));
  await arrowTo(page, list(page, "/data"), "ml-lab");

  await page.keyboard.press("Enter");
  await expect(list(page, "ml-lab")).toBeVisible();
  await expect(currentFolder(page)).toHaveText("ml-lab");

  await page.keyboard.press("Backspace");
  await expect(list(page, "/data")).toBeVisible();
  await expect(highlighted(list(page, "/data"))).toContainText("ml-lab");
});

test("a folder with 100,000 items keeps the document small", async ({ page }) => {
  await openResultOf(page, { cached: "100000" });
  await row(page, list(page, "/data"), "cache").dblclick();
  const grid = list(page, "cache");

  // By name, the one file that is not an `entry-` comes last.
  const name = grid.getByRole("columnheader", { name: "Name" });
  await name.getByRole("button").click();
  if ((await name.getAttribute("aria-sort")) !== "ascending") {
    await name.getByRole("button").click();
  }
  await expect(rows(page, grid).first()).toContainText("entry-000001");
  expect(await grid.getByRole("row").count()).toBeLessThan(200);

  await tabTo(page, grid);
  await page.keyboard.press("End");

  await expect(highlighted(grid)).toContainText("index.db");
  await expect(highlighted(grid)).toBeInViewport();
  expect(await grid.getByRole("row").count()).toBeLessThan(200);
});
