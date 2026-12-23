import {
  arrowTo,
  button,
  expect,
  highlighted,
  list,
  openApp,
  resultHeading,
  tab,
  tabTo,
  test,
} from "./fixtures";

test("the keyboard alone leads from the overview to a file deep in a folder", async ({ page }) => {
  await openApp(page);
  await tabTo(page, button(page, "Scan a folder"));
  await page.keyboard.press("Enter");
  await expect(resultHeading(page)).toBeVisible();

  await tabTo(page, list(page, "/data"));
  // Tab is not pressed again: the focus has to stay in the list from folder to folder.
  for (const [folder, child] of [
    ["/data", "ml-lab"],
    ["ml-lab", "models"],
    ["models", "checkpoints"],
  ] as const) {
    await arrowTo(page, list(page, folder), child);
    await page.keyboard.press("Enter");
  }
  await arrowTo(page, list(page, "checkpoints"), "step-8000.pt");

  await expect(highlighted(list(page, "checkpoints"))).toContainText("step-8000.pt");
});

test("the keyboard alone searches for duplicates and shows one of them", async ({ page }) => {
  await openApp(page);
  await tabTo(page, button(page, "Scan a folder"));
  await page.keyboard.press("Enter");
  await expect(resultHeading(page)).toBeVisible();

  await tabTo(page, tab(page, "Folders"));
  for (const name of ["Changes", "Projects", "Large files", "Duplicates"]) {
    await page.keyboard.press("ArrowRight");
    await expect(tab(page, name)).toBeFocused();
  }
  await tabTo(page, button(page, "Look for duplicates"));
  await page.keyboard.press("Enter");
  await expect(button(page, "Search again")).toBeFocused();

  const first = button(page, "Show 2026-11.tar.zst in its folder").first();
  await tabTo(page, first);
  await page.keyboard.press("Enter");
  await expect(highlighted(list(page, "backups"))).toContainText("2026-11.tar.zst");
});
