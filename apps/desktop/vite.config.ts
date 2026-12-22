import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: { tsconfigPaths: true },
  // Keep Tauri's compiler output on screen when Vite starts.
  clearScreen: false,
  server: {
    // Must match devUrl in src-tauri/tauri.conf.json.
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  // The oldest WebKit that Tailwind 4 supports.
  build: { target: "safari16.4" },
  test: {
    environment: "jsdom",
    setupFiles: "./src/test/setup.ts",
  },
});
