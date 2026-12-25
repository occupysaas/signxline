import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { gzipSync } from "node:zlib";

import vue from "@vitejs/plugin-vue";
import type { Plugin } from "vite";
import { defineConfig } from "vitest/config";

// Puts a gzipped copy beside each script and style. The server has no compression
// of its own, and it sends these as they are.
function gzip(): Plugin {
  let folder = "";
  return {
    name: "gzip",
    apply: "build",
    configResolved(config) {
      folder = join(config.root, config.build.outDir, config.build.assetsDir);
    },
    closeBundle() {
      for (const name of readdirSync(folder).filter((name) => /\.(js|css)$/.test(name))) {
        const file = join(folder, name);
        writeFileSync(`${file}.gz`, gzipSync(readFileSync(file), { level: 9 }));
      }
    },
  };
}

export default defineConfig({
  plugins: [vue(), gzip()],
  // The page is at /s/<token>, /signing/view/<token> and /signing/s/<id>, and its
  // files are at /signing/assets/.
  base: "/signing/",
  build: {
    outDir: "dist",
    target: "safari15",
    // The page's policy allows no script or style inside the page.
    modulePreload: { polyfill: false },
    // Every file has its hash in its name, also a small one.
    assetsInlineLimit: 0,
  },
  test: {
    environment: "happy-dom",
    include: ["src/**/*.test.ts", "e2e/sample/*.test.ts"],
    // Only ends a test that hangs. No test may fail because the machine is busy.
    testTimeout: 120_000,
    hookTimeout: 120_000,
  },
});
