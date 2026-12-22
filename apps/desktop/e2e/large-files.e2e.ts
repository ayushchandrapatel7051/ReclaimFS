import { button, expect, highlighted, list, openResultOf, tab, test } from "./fixtures";

test("the smallest size changes which files are listed", async ({ page }) => {
  await openResultOf(page);
  await tab(page, "Large files").click();
  const table = page.getByRole("table", { name: "Large files" });
  const size = page.getByRole("combobox", { name: "Smallest size" });
  await expect(table).toContainText("holiday.mkv");

  await size.selectOption("10 MiB");
  await expect(table).toContainText("holiday.mkv");
  const first = await table.getByRole("row").count();

  await size.selectOption("5 GiB");
  await expect(table.getByRole("row")).not.toHaveCount(first);
});

test("a large file can be shown in its folder", async ({ page }) => {
  await openResultOf(page);
  await tab(page, "Large files").click();

  await button(page, "Show llama-8b-q4.gguf in its folder").click();

  await expect(tab(page, "Folders")).toHaveAttribute("aria-selected", "true");
  await expect(highlighted(list(page, "models"))).toContainText("llama-8b-q4.gguf");
});
