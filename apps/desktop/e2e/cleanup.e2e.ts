import type { Page } from "@playwright/test";
import { button, expect, expectAccessible, openResultOf, tab, tabTo, test } from "./fixtures";

const everything = (page: Page) =>
  page.getByRole("checkbox", { name: /^Select everything of low risk: / });
const box = (page: Page, name: string) => page.getByRole("checkbox", { name, exact: true });
const bar = (page: Page) => page.getByRole("region", { name: "Selection" });
const dialog = (page: Page) => page.getByRole("dialog");
const move = (page: Page) => page.getByRole("button", { name: /^Move .* to the trash$/ });

async function openProjects(page: Page, parameters: Record<string, string> = {}) {
  await openResultOf(page, parameters);
  await tab(page, "Projects").click();
  await expect(page.getByRole("table", { name: "Projects" })).toBeVisible();
}

async function openPreview(page: Page, parameters: Record<string, string> = {}) {
  await openProjects(page, parameters);
  await everything(page).click();
  await button(page, "Preview cleanup").click();
  await expect(move(page)).toBeVisible();
}

test("picking: as a group, by project and one by one", async ({ page }) => {
  await openProjects(page);
  await expect(bar(page)).toBeHidden();

  await everything(page).click();
  await expect(everything(page)).toBeChecked();
  await expect(bar(page)).toContainText("6 items selected");
  // What needs a look is not part of the group.
  await button(page, "old-shop").click();
  await expect(box(page, "Select Yarn packages in old-shop")).toBeChecked();
  const look = box(page, "Select Website build output in old-shop");
  await expect(look).not.toBeChecked();
  await look.click();
  await expect(bar(page)).toContainText("7 items selected");

  // A closed project says what is picked in it.
  await button(page, "old-shop").click();
  await expect(page.getByRole("row").filter({ hasText: "old-shop" })).toContainText(
    "2 of 2 selected",
  );

  // The boxes below stay where they are, so that the next click does not miss.
  const below = page.getByRole("checkbox", { name: "Select everything of low risk in" }).last();
  const before = await below.boundingBox();
  await box(page, "Select everything of low risk in web-app").click();
  await expect(everything(page)).toHaveAttribute("aria-checked", "mixed");
  expect(await below.boundingBox()).toEqual(before);
  await expect(bar(page)).toContainText("5 items selected");

  // What is protected has no checkbox.
  await button(page, "ml-lab").click();
  const found = page.getByRole("list", { name: "Found in ml-lab" });
  await expect(found).toContainText("Protected");
  await expect(found.getByRole("checkbox")).toHaveCount(0);

  await tab(page, "Folders").click();
  await expect(bar(page)).toContainText("5 items selected");
});

test("what the user keeps is not picked any more", async ({ page }) => {
  await openProjects(page);
  await everything(page).click();
  await button(page, "web-app").click();
  await button(page, "Never suggest anything in it").click();
  await expect(bar(page)).toContainText("4 items selected");
});

test("a preview that is cancelled changes nothing", async ({ page }) => {
  await openPreview(page);
  await expect(button(page, "Cancel")).toBeFocused();
  await expect(dialog(page)).toContainText("Freed now: nothing");
  await expectAccessible(page);
  await page.keyboard.press("Enter");

  await expect(dialog(page)).toBeHidden();
  await expect(bar(page)).toContainText("6 items selected");
  await expect(button(page, "Preview cleanup")).toBeFocused();
});

test("an approved preview ends with what was done", async ({ page }) => {
  await openPreview(page, { cleanup: "3000" });
  await move(page).click();
  await expect(dialog(page)).toContainText(/Item \d of 6/);
  await expect(button(page, "Stop after this item")).toBeVisible();
  await expectAccessible(page);
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeVisible();

  await expect(dialog(page)).toContainText("6 items were moved to the trash.");
  await expect(dialog(page)).toContainText("free only once the trash is emptied");
  await expect(dialog(page)).toContainText("Cleanups");
  await expectAccessible(page);

  await button(page, "Close").click();
  await expect(bar(page)).toBeHidden();
  await expect(page.getByRole("heading", { level: 1 })).toBeFocused();
  await expect(page.getByText("This result is from before the cleanup.")).toBeVisible();
  await expect(page.getByRole("table", { name: "Projects" })).toBeVisible();
});

test("an item that changed is skipped, with the reason", async ({ page }) => {
  await openPreview(page, { changed: "/data/web-app/node_modules" });
  await move(page).click();
  const skipped = dialog(page).getByRole("list", { name: "Not moved" });
  await expect(skipped).toContainText("/data/web-app/node_modules");
  await expect(skipped).toContainText("It has changed since the preview.");
  await expect(dialog(page)).toContainText("5 items were moved to the trash. 1 item was not.");

  await button(page, "Scan again").click();
  await expect(dialog(page)).toBeHidden();
  await expect(page.getByRole("heading", { level: 1, name: "Folders" })).toBeVisible();
});

test("an expired preview asks for a new one", async ({ page }) => {
  await page.clock.install();
  await openPreview(page);
  await page.clock.fastForward("16:00");
  await expect(move(page)).toBeHidden();
  await expect(dialog(page).getByRole("alert")).toContainText("no longer valid");
  await expectAccessible(page);

  await button(page, "Check again").click();
  await expect(move(page)).toBeVisible();
});

test("the keyboard alone leads from picking to the result", async ({ page }) => {
  await openProjects(page);
  await tabTo(page, everything(page));
  await page.keyboard.press("Space");
  await tabTo(page, button(page, "Preview cleanup"));
  await page.keyboard.press("Enter");
  await expect(button(page, "Cancel")).toBeFocused();

  // The list scrolls by keyboard, and an entry opens.
  await page.keyboard.press("Shift+Tab");
  await expect(dialog(page).getByRole("region", { name: "What would happen" })).toBeVisible();
  const details = dialog(page).locator("summary").first();
  await tabTo(page, details);
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toContainText("Get it back with npm ci");

  await tabTo(page, move(page));
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toContainText("6 items were moved to the trash.");
  await tabTo(page, button(page, "Close"));
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { level: 1 })).toBeFocused();
});

for (const text of ["100%", "200%"]) {
  test(`a narrow window with text at ${text}`, async ({ page }) => {
    await page.setViewportSize({ width: 400, height: 600 });
    await openProjects(page);
    await page.addStyleTag({ content: `html { font-size: ${text}; }` });
    await everything(page).click();

    // The bar covers nothing: the end of the page can be scrolled above it.
    await button(page, "web-app").click();
    const last = page.getByRole("list", { name: "Versions of Rust" }).getByRole("listitem").last();
    await last.scrollIntoViewIfNeeded();
    await page.mouse.wheel(0, 2000);
    await expect
      .poll(async () => {
        const end = await last.boundingBox();
        const top = await bar(page).boundingBox();
        return end && top ? end.y + end.height - top.y : Number.NaN;
      })
      .toBeLessThanOrEqual(1);

    await button(page, "Preview cleanup").click();
    for (const target of [button(page, "Cancel"), move(page)]) {
      await target.scrollIntoViewIfNeeded();
      await expect(target).toBeInViewport({ ratio: 1 });
    }
    const content = await dialog(page).evaluate((element) => [
      element.scrollWidth,
      element.clientWidth,
    ]);
    expect(content[0]).toBe(content[1]);
    await expectAccessible(page);
  });
}
