import js from "@eslint/js";
import { defineConfig, globalIgnores } from "eslint/config";
import reactHooks from "eslint-plugin-react-hooks";
import tseslint from "typescript-eslint";

const offline = "ReclaimFS works offline. Data comes from Tauri commands, never from the network.";

export default defineConfig([
  globalIgnores(["dist", "src-tauri", "src/bindings.ts", "playwright-report", "test-results"]),
  js.configs.recommended,
  {
    files: ["**/*.{ts,tsx}"],
    extends: [
      tseslint.configs.strictTypeChecked,
      tseslint.configs.stylisticTypeChecked,
      reactHooks.configs.flat.recommended,
    ],
    languageOptions: {
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
    },
    rules: {
      "no-restricted-globals": [
        "error",
        { name: "fetch", message: offline },
        { name: "XMLHttpRequest", message: offline },
        { name: "WebSocket", message: offline },
        { name: "EventSource", message: offline },
      ],
    },
  },
  {
    // The client of the driver, which listens on this computer. No part of the program.
    files: ["e2e-app/**/*.ts"],
    rules: { "no-restricted-globals": "off" },
  },
]);
