import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import process from "node:process";

const host = process.env.TAURI_DEV_HOST;

// Vite options tailored for Tauri development.
export default defineConfig(() => ({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
  test: {
    environment: "jsdom",
    setupFiles: "./src/setupTests.ts",
    // App-level tests mount the whole app and drive several screens; on a
    // loaded machine (parallel files plus a Rust build) 10 s is not enough and
    // produced timeouts that were not hangs. 20 s stays bounded.
    testTimeout: 20_000,
    // jsdom workers are memory-hungry: 24 default workers on a 24-core box
    // starve each other and make async assertions miss their window. Eight is
    // plenty for 50 files and keeps the run deterministic.
    poolOptions: { threads: { maxThreads: 8, minThreads: 2 } },
    css: true,
    exclude: ["e2e/**", "node_modules/**", "dist/**"],
  },
}));
