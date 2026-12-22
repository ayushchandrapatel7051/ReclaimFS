import { expect, openApp, test } from "./fixtures";

// Without this, the block in the fixtures could stop working and every test would still pass.
test("a request to another host is blocked and reported", async ({ page, otherHosts }) => {
  await openApp(page);
  await page.evaluate(
    () =>
      new Promise((resolve) => {
        const image = new Image();
        image.onerror = resolve;
        image.src = "http://example.invalid/pixel.png";
      }),
  );
  expect(otherHosts).toEqual(["http://example.invalid/pixel.png"]);
  otherHosts.length = 0;
});
