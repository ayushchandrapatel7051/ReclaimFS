import {
  arrowTo,
  button,
  expect,
  highlighted,
  list,
  openApp,
  resultHeading,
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
