// What of Node's own part can be tested without signxline.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { inRunner } from "./fixture.mjs";
import { parsePins } from "./pins.mjs";

const harness = fileURLToPath(new URL("..", import.meta.url));

test("each suite of Node runs exactly the pinned test, and doesn't pass without signxline", async (t) => {
  const { tests } = parsePins(readFileSync(join(harness, "pins.toml"), "utf8")).sources.node;
  assert.deepEqual(Object.keys(tests), ["1", "2", "10"]);
  for (const [scenario, [name, ...more]] of Object.entries(tests)) {
    assert.deepEqual(more, []);
    // Mocha then only names the tests that it would run.
    const named = await inRunner(t, "node", ["suite", scenario], ["-e", "MOCHA_OPTIONS=--dry-run"]);
    assert.deepEqual(named, { status: 0, lines: [JSON.stringify({ name, result: "pass" })] });
    const { status, lines } = await inRunner(t, "node", ["suite", scenario]);
    assert.notEqual(status, 0);
    assert.deepEqual(lines.map((line) => JSON.parse(line).result), ["fail"]);
  }
  assert.deepEqual(await inRunner(t, "node", ["suite", "3"]), { status: 2, lines: [""] });
});

test("Node's driver tells an error as its answer", async (t) => {
  const { status, lines } = await inRunner(t, "node", ["driver", "14", "{}"]);
  assert.deepEqual([status, JSON.parse(lines.at(-1))], [1, { error: "no driver for scenario 14" }]);
});
