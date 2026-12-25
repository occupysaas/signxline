import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterEach, beforeEach, test } from "node:test";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

import { LIMIT, sizes, verdict } from "./budget.mjs";

let folder;

beforeEach(() => {
  folder = mkdtempSync(join(tmpdir(), "budget-"));
});

afterEach(() => rmSync(folder, { recursive: true }));

function put(name, content) {
  const file = join(folder, name);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, content);
}

function run() {
  const script = fileURLToPath(new URL("budget.mjs", import.meta.url));
  return spawnSync(process.execPath, [script, folder], { encoding: "utf8" });
}

test("every script and style counts, in any folder, and nothing else", () => {
  const script = "let a = 1;".repeat(50);
  put("index.html", "<!doctype html>");
  put("assets/a.js", script);
  put("assets/a.js.gz", gzipSync(script));
  put("assets/later/b.mjs", script);
  put("c.css", "a{}");
  put("assets/page.png", randomBytes(200_000));
  const found = sizes(folder);
  assert.deepEqual(found.map(([name]) => name).sort(), [
    join("assets", "a.js"),
    join("assets", "later", "b.mjs"),
    "c.css",
  ]);
  assert.equal(
    found.find(([name]) => name === join("assets", "a.js"))[1],
    gzipSync(script, { level: 9 }).length,
  );
  assert.equal(run().status, 0);
});

test("the limit itself is too much", () => {
  assert.equal(LIMIT, 150_000);
  assert.equal(verdict([["a.js", 149_999]]).ok, true);
  assert.equal(verdict([["a.js", 149_000], ["b.css", 1_000]]).ok, false);
});

test("a build that is too large fails", () => {
  // Random bytes can't be compressed.
  put("assets/a.js", randomBytes(100_000));
  assert.equal(run().status, 0);
  put("assets/b.js", randomBytes(50_000));
  const { status, stderr } = run();
  assert.equal(status, 1);
  assert.match(stderr, /over the budget/);
});

test("a build without a script fails, so that a wrong folder doesn't pass", () => {
  put("index.html", "<!doctype html>");
  assert.equal(run().status, 1);
  rmSync(join(folder, "index.html"));
  assert.equal(verdict([]).ok, false);
});
