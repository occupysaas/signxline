import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, relative, sep } from "node:path";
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

// Keep the licence input outside the files embedded in the server.
function listModules(): Plugin {
  let root = "";
  return {
    name: "list-modules",
    apply: "build",
    configResolved(config) {
      if (config.build.outDir === "dist") root = config.root;
    },
    generateBundle() {
      if (!root) return; // The sample page builds elsewhere.
      const names = [...this.getModuleIds()].map((id) =>
        // A virtual module has no file, so its name stays as it is.
        id.startsWith("\0") ? id : relative(root, id.replace(/\?.*$/s, "")).split(sep).join("/"),
      );
      const text = JSON.stringify([...new Set(names)].sort(), null, 2);
      writeFileSync(join(root, "page-modules.json"), `${text}\n`);
    },
  };
}

export default defineConfig({
  plugins: [vue(), listModules(), gzip()],
  // The page is at /s/<token>, /signing/view/<token> and /signing/s/<id>, and its
  // files are at /signing/assets/.
  base: "/signing/",
  // Vite would copy whatever lies in a folder "public" into the server.
  publicDir: false,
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
