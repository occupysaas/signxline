import assert from "node:assert/strict";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { docker, start } from "./fixture.mjs";
import { assertGone, harnessWith } from "./run-fixture.mjs";

// The runner of Node with another setting in compose.yaml, in place of its network.
const withNetwork = (harness, setting) => {
  const file = join(harness.copy, "compose.yaml");
  const text = readFileSync(file, "utf8");
  const changed = text
    .replace("  networks: [examples]\n\nservices:", `  ${setting}\n\nservices:`)
    .replace("\nnetworks:\n", "\nnetworks:\n  normal:\n");
  assert.ok(changed.includes(setting) && changed.includes("  normal:\n"));
  writeFileSync(file, changed);
};
for (const [what, setting] of [
  ["on a second, normal network", "networks: [examples, normal]"],
  ["on the host's network", "network_mode: host"],
  ["with a port on the host", 'networks: [examples]\n  ports: ["127.0.0.1::80"]'],
]) {
  test(`a runner ${what} stops the run before an example runs`, async (t) => {
    const harness = await harnessWith(t, "node", "true");
    withNetwork(harness, setting);
    const run = start(harness);
    const { status, out } = await run.ended;
    assert.match(out, new RegExp(`FAILED  These containers have a network or a port .*: ${run.project()}-node-1$`, "m"));
    assert.doesNotMatch(out, /node: built/);
    assert.equal(status, 1);
    assertGone(run, harness);
  });
}

test("a network joined while the examples run fails the run", async (t) => {
  const harness = await harnessWith(t, "node", "until test -e /build/go; do sleep 0.1; done");
  // An older report may not stay either.
  mkdirSync(join(harness.cache, "report"));
  const run = start(harness);
  await run.until("isolation: checked");
  const [normal, node] = [`${run.project()}-test-normal`, `${run.project()}-node-1`];
  docker("network", "create", normal);
  t.after(() => docker("network", "rm", normal));
  docker("network", "connect", normal, node);
  docker("exec", node, "touch", "/build/go");
  const { status, out } = await run.ended;
  assert.match(out, new RegExp(`node: built\nFAILED  These containers have a network or a port .*: ${node}$`, "m"));
  assert.doesNotMatch(out, /RESULT|not run/);
  assert.deepEqual(readdirSync(harness.cache).filter((name) => name.startsWith("report")), []);
  assert.equal(status, 1);
  assertGone(run, harness);
});
