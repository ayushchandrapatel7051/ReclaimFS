import { AxeBuilder } from "@axe-core/playwright";
import { test as base, expect, type Locator, type Page } from "@playwright/test";

export { expect };

export const test = base.extend<{ otherHosts: string[] }>({
  /**
   * The requests to any host but the dev server. They are blocked, and a test fails if there are any,
   * because the app works offline. It also fails on an error in the console.
   */
  otherHosts: [
    async ({ context, page, baseURL }, provide) => {
      const home = new URL(baseURL ?? "").host;
      const elsewhere = (url: URL) => url.host !== home;
      const requests: string[] = [];
      const errors: string[] = [];
      await context.route(elsewhere, (route) => {
        requests.push(route.request().url());
        return route.abort();
      });
      await context.routeWebSocket(elsewhere, async (socket) => {
        requests.push(socket.url());
        await socket.close();
      });
      page.on("pageerror", (error) => errors.push(String(error)));
      page.on("console", (message) => {
        // Chrome asks for an icon that the test page does not have.
        const { url } = message.location();
        // A blocked request is reported as such, below.
        const blocked = requests.includes(url);
        if (message.type() === "error" && !blocked && !url.endsWith("/favicon.ico")) {
          errors.push(message.text());
        }
      });

      await provide(requests);

      expect(requests, "requests to other hosts").toEqual([]);
      expect(errors, "errors in the console").toEqual([]);
    },
    { auto: true },
  ],
});

/** Opens the app. `parameters` are those of src/test/browser.ts. */
export async function openApp(page: Page, parameters: Record<string, string> = {}) {
  const query = new URLSearchParams({
    scan: "200",
    search: "200",
    cached: "500",
    latency: "5",
    ...parameters,
  });
  await page.goto(`/src/test/index.html?${query.toString()}`);
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
}

export const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

export const tab = (page: Page, name: string) => page.getByRole("tab", { name, exact: true });

export const list = (page: Page, folder: string) =>
  page.getByRole("grid", { name: `Contents of ${folder}`, exact: true });

export const map = (page: Page, folder: string) =>
  page.getByRole("listbox", { name: `Map of ${folder}`, exact: true });

/** The rows of items, without the row of column headers. */
export const rows = (page: Page, grid: Locator) =>
  grid.getByRole("row").filter({ hasNot: page.getByRole("columnheader") });

export const row = (page: Page, grid: Locator, text: string) =>
  rows(page, grid).filter({ hasText: text });

export const highlighted = (grid: Locator) => grid.locator('[role="row"][aria-selected="true"]');

export const currentFolder = (page: Page) =>
  page.getByRole("navigation", { name: "Folder path" }).locator('[aria-current="location"]');

export const resultHeading = (page: Page) =>
  page.getByRole("heading", { level: 1, name: "Folders" });

/** Scans the invented folder and waits for the result. */
export async function scanFolder(page: Page) {
  await button(page, "Scan a folder").click();
  await expect(resultHeading(page)).toBeVisible();
}

export async function openResultOf(page: Page, parameters: Record<string, string> = {}) {
  await openApp(page, parameters);
  await scanFolder(page);
}

/** Presses Tab until the focus is on `target` or inside it. Column headers do not count. */
export async function tabTo(page: Page, target: Locator) {
  await expect(target).toBeVisible();
  for (let presses = 0; presses < 60; presses += 1) {
    const reached = await target.evaluate(
      (element) =>
        element.contains(document.activeElement) &&
        !document.activeElement?.closest('[role="columnheader"]'),
    );
    if (reached) return;
    await page.keyboard.press("Tab");
  }
  throw new Error("Tab never reached the element");
}

/** Moves the highlight of the focused list to the item that shows `text`. */
export async function arrowTo(page: Page, grid: Locator, text: string) {
  await expect(rows(page, grid).first()).toBeVisible();
  await page.keyboard.press("Home");
  const count = await rows(page, grid).count();
  for (let presses = 0; presses < count; presses += 1) {
    if ((await highlighted(grid).filter({ hasText: text }).count()) > 0) return;
    await page.keyboard.press("ArrowDown");
  }
  await expect(highlighted(grid)).toContainText(text);
}

/**
 * Fails on a serious or critical finding of axe, in light and in dark. Lesser findings are noted in the
 * report.
 */
export async function expectAccessible(page: Page) {
  // Exercise both palettes even though first launch now defaults to Light.
  await page.evaluate(() => {
    document.documentElement.removeAttribute("data-appearance");
  });
  // A colour that is still fading would be measured halfway.
  await page.addStyleTag({ content: "*, *::before, *::after { transition: none !important; }" });
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    const { violations } = await new AxeBuilder({ page }).analyze();
    const severe = violations.filter(({ impact }) => impact === "serious" || impact === "critical");
    for (const violation of violations.filter((violation) => !severe.includes(violation))) {
      test.info().annotations.push({
        type: "axe",
        description: `${colorScheme}: ${violation.impact ?? "unrated"} ${violation.id}: ${violation.help}`,
      });
    }
    expect(
      severe.map(
        ({ id, nodes }) => `${id}: ${nodes.map(({ target }) => String(target)).join(", ")}`,
      ),
      `serious accessibility findings in ${colorScheme}`,
    ).toEqual([]);
  }
}
