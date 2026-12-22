import { defineConfig, devices } from "@playwright/test";

// Neither the port nor the cache of `npm run dev`, so that the tests run while the app is open.
const PORT = 1434;
const ORIGIN = `http://127.0.0.1:${String(PORT)}`;

/** The UI in a browser, with the invented disk of src/test in place of the Rust side. */
export default defineConfig({
  testDir: "e2e",
  // Vitest takes `*.test.*` and `*.spec.*`, so this name keeps the two apart.
  testMatch: "*.e2e.ts",
  fullyParallel: true,
  workers: 2,
  // A test that only passes on the second attempt is broken.
  retries: 0,
  forbidOnly: Boolean(process.env.CI),
  timeout: 30_000,
  expect: { timeout: 5_000 },
  reporter: [["list"], ["html", { open: "never" }]],
  use: {
    ...devices["Desktop Chrome"],
    // The Chrome of the system, so that nothing is downloaded.
    channel: "chrome",
    baseURL: ORIGIN,
    viewport: { width: 1000, height: 720 },
    colorScheme: "light",
    locale: "en-US",
    timezoneId: "UTC",
    contextOptions: { reducedMotion: "reduce" },
    actionTimeout: 5_000,
    serviceWorkers: "block",
    trace: "retain-on-failure",
  },
  webServer: {
    command: `npx vite --mode e2e --port ${String(PORT)} --strictPort --host 127.0.0.1`,
    url: `${ORIGIN}/src/test/index.html`,
    // Another server on this port could serve another copy of the code.
    reuseExistingServer: false,
  },
});
