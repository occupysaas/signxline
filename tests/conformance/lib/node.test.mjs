// What of Node's own part can be tested without signxline.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { generateKeyPairSync } from "node:crypto";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { folder } from "./fixture.mjs";
import { parsePins } from "./pins.mjs";

const harness = fileURLToPath(new URL("..", import.meta.url));
const cache = process.env.CONFORMANCE_CACHE || join(harness, ".cache");
const prepared = join(cache, "prepared.json");
const image = existsSync(prepared) && JSON.parse(readFileSync(prepared, "utf8")).runners?.node?.image;

// The status and the lines on stdout of a command in Node's image, which has no network.
function inNode(t, command, env = []) {
  assert.ok(image, "this test needs the image for Node: run `make conformance-prepare LANG=node` first");
  const trust = folder(t);
  const { privateKey } = generateKeyPairSync("rsa", {
    modulusLength: 2048,
    publicKeyEncoding: { type: "spki", format: "pem" },
    privateKeyEncoding: { type: "pkcs1", format: "pem" },
  });
  writeFileSync(join(trust, "app.key"), privateKey);
  writeFileSync(join(trust, "app.json"), JSON.stringify({ user: "user", integrationKey: "key" }));
  const mounts = { [join(cache, "sources/node")]: "/source", [join(harness, "node")]: "/harness", [trust]: "/trust" };
  const args = Object.entries(mounts).flatMap(([from, to]) => ["-v", `${from}:${to}:ro`]);
  const all = ["run", "--rm", "--pull", "never", "--network", "none", "--security-opt", "label=disable", ...env, ...args, image, ...command];
  try {
    return { status: 0, lines: execFileSync("docker", all, { encoding: "utf8", stdio: "pipe" }).trim().split("\n") };
  } catch (error) {
    return { status: error.status, lines: error.stdout.trim().split("\n") };
  }
}

test("each suite of Node runs exactly the pinned test, and doesn't pass without signxline", (t) => {
  const { tests } = parsePins(readFileSync(join(harness, "pins.toml"), "utf8")).sources.node;
  assert.deepEqual(Object.keys(tests), ["1", "2", "10"]);
  for (const [scenario, [name, ...more]] of Object.entries(tests)) {
    assert.deepEqual(more, []);
    // Mocha then only names the tests that it would run.
    const named = inNode(t, ["suite", scenario], ["-e", "MOCHA_OPTIONS=--dry-run"]);
    assert.deepEqual(named, { status: 0, lines: [JSON.stringify({ name, result: "pass" })] });
    const { status, lines } = inNode(t, ["suite", scenario]);
    assert.notEqual(status, 0);
    assert.deepEqual(lines.map((line) => JSON.parse(line).result), ["fail"]);
  }
  assert.deepEqual(inNode(t, ["suite", "3"]), { status: 2, lines: [""] });
});

test("Node's driver tells an error as its answer", (t) => {
  const { status, lines } = inNode(t, ["driver", "14", "{}"]);
  assert.deepEqual([status, JSON.parse(lines.at(-1))], [1, { error: "no driver for scenario 14" }]);
});
