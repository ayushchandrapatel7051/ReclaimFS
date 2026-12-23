import { join } from "node:path";
import { defineConfig } from "@playwright/test";

const results = process.env.RECLAIMFS_TEST_RESULTS;
if (!results) throw new Error("Start these tests with `npm run test:app`.");

/** Only the runner of Playwright is used here, no browser: the program brings its own web view. */
export default defineConfig({
  testDir: ".",
  testMatch: "*.app.ts",
  // Each test has a screen and folders of its own, but one program at a time is easier on a small
  // machine, and timing problems show up less.
  workers: 1,
  retries: 0,
  forbidOnly: Boolean(process.env.CI),
  timeout: 90_000,
  expect: { timeout: 20_000 },
  reporter: [["list"]],
  // The work folder of a test. It is emptied at the start and kept only for a test that failed.
  outputDir: join(results, "output"),
  preserveOutput: "failures-only",
});
