import { currentFolder, expect, highlighted, list, map, openResultOf, test } from "./fixtures";

test("a click in the map highlights the row in the list", async ({ page }) => {
  await openResultOf(page);
  const area = map(page, "/data");
  const box = await area.boundingBox();
  if (!box) throw new Error("the map is not on the page");

  // The largest folder fills the left part of the map.
  await area.click({ position: { x: box.width * 0.15, y: box.height * 0.5 } });

  await expect(highlighted(list(page, "/data"))).toContainText("ml-lab");
});

test("the map opens and leaves folders with the keyboard", async ({ page }) => {
  await openResultOf(page);
  await map(page, "/data").focus();

  await page.keyboard.press("Home");
  await expect(highlighted(list(page, "/data"))).toContainText("ml-lab");
  await page.keyboard.press("ArrowRight");
  await expect(highlighted(list(page, "/data"))).not.toContainText("ml-lab");

  await page.keyboard.press("Home");
  await page.keyboard.press("Enter");
  await expect(map(page, "ml-lab")).toBeVisible();
  await expect(currentFolder(page)).toHaveText("ml-lab");

  await page.keyboard.press("Escape");
  await expect(map(page, "/data")).toBeVisible();
  await expect(highlighted(list(page, "/data"))).toContainText("ml-lab");
});
