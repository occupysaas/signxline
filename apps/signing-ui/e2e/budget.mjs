// Adds up the gzipped size of every script and style of a build, lazy ones
// included (Plan 1.5 spec §1.1).
//
//   node e2e/budget.mjs [<folder>]
//
// Exit code 0, or 1 at 150 000 bytes or more, or if the folder has no script.

import { readdirSync, readFileSync, realpathSync } from "node:fs";
import { join, relative } from "node:path";
import { pathToFileURL } from "node:url";
import { gzipSync } from "node:zlib";

export const LIMIT = 150_000;

// The name and the gzipped size of each file that counts.
export function sizes(folder) {
  return readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && /\.(m?js|css)$/.test(entry.name))
    .map((entry) => {
      const file = join(entry.parentPath, entry.name);
      return [relative(folder, file), gzipSync(readFileSync(file), { level: 9 }).length];
    });
}

export function verdict(files) {
  const total = files.reduce((sum, [, size]) => sum + size, 0);
  const script = files.some(([name]) => name.endsWith("js"));
  return { total, ok: script && total < LIMIT };
}

function main([folder = "dist"]) {
  const files = sizes(folder);
  for (const [name, size] of files) {
    console.log(`${String(size).padStart(8)}  ${name}`);
  }
  const { total, ok } = verdict(files);
  console.log(`${String(total).padStart(8)}  ${folder}, gzipped; the budget is under ${LIMIT}`);
  if (!ok) {
    console.error(total < LIMIT ? `${folder}: no script in it` : `${folder}: over the budget`);
  }
  return ok ? 0 : 1;
}

// Only when started directly, not when a test imports it.
if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  process.exitCode = main(process.argv.slice(2));
}
