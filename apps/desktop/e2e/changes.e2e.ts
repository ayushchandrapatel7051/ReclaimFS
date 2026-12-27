import type { Page } from "@playwright/test";
import { expect, expectAccessible, openResultOf, tab, tabTo, test } from "./fixtures";

const chart = (page: Page) => page.getByRole("listbox", { name: "Disk space over time" });
const earlier = (page: Page) => page.getByRole("combobox", { name: "Compare the earlier scan" });
const chosen = (page: Page) => earlier(page).locator("option:checked");

async function openChanges(page: Page, parameters: Record<string, string> = {}) {
  await openResultOf(page, parameters);
  await tab(page, "Changes").click();
  await expect(page.getByRole("heading", { name: "Earlier scans" })).toBeVisible();
}

test("a point shows its scan to the pointer, and a click compares from it", async ({ page }) => {
  await openChanges(page);
  await expect(chosen(page)).toHaveText("21 Dec 2026, 00:00");
  const oldest = chart(page).getByRole("option").first();
  await oldest.hover();
  await expect(page.getByTestId("timeline-tooltip")).toContainText("21 Oct 2026, 00:00");
  await oldest.click();
  await expect(chosen(page)).toHaveText("21 Oct 2026, 00:00");
  await expect(page.getByRole("status").getByRole("heading", { level: 2 })).toContainText(
    "21 Oct 2026",
  );
});

test("the keyboard reaches the chart once and moves between its points", async ({ page }) => {
  await openChanges(page);
  await tabTo(page, chart(page));
  await expect(page.getByTestId("timeline-tooltip")).toContainText("21 Dec 2026");
  await page.keyboard.press("Home");
  await expect(page.getByTestId("timeline-tooltip")).toContainText("21 Oct 2026");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Enter");
  await expect(chosen(page)).toHaveText("18 Nov 2026, 00:00");
  await page.keyboard.press("Tab");
  await expect(earlier(page)).toBeFocused();
});

test("the chart follows the width of the window", async ({ page }) => {
  await openChanges(page);
  for (const width of [1000, 340, 800]) {
    await page.setViewportSize({ width, height: 720 });
    await expect
      .poll(() =>
        chart(page).evaluate((box) => {
          const svg = box.querySelector("svg");
          return svg ? box.clientWidth - svg.getBoundingClientRect().width : null;
        }),
      )
      .toBe(0);
  }
});

test("an item leads to its folder", async ({ page }) => {
  await openChanges(page);
  await page
    .getByRole("list", { name: "What has grown" })
    .getByRole("button", { name: "Show qwen-7b-q5.gguf in its folder" })
    .click();
  await expect(tab(page, "Folders")).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("grid", { name: "Contents of models" })).toBeVisible();
});

test("the changes are accessible", async ({ page }) => {
  await openChanges(page);
  await earlier(page).selectOption({ label: "2 Dec 2026, 00:00" });
  await expect(page.getByRole("list", { name: "Large files that have moved" })).toBeVisible();
  await chart(page).focus();
  await page.getByRole("button", { name: "Remove" }).first().click();
  await expectAccessible(page);
});

test("the changes in a narrow window are accessible", async ({ page }) => {
  await page.setViewportSize({ width: 400, height: 600 });
  await openChanges(page);
  await expectAccessible(page);
});

for (const [name, parameters] of [
  ["a single scan", { earlier: "0" }],
  ["scans that are not saved", { earlier: "0", snapshots: "off" }],
] as const) {
  test(`${name} can be read`, async ({ page }) => {
    await openChanges(page, parameters);
    await expect(chart(page)).toHaveCount(0);
    await expectAccessible(page);
  });
}
