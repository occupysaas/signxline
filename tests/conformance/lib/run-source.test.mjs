import assert from "node:assert/strict";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { dockerInFront, start } from "./fixture.mjs";
import { assertGone, harnessWith } from "./run-fixture.mjs";

test("a build that fails fails the run", async (t) => {
  const harness = await harnessWith(t, "node", "echo broken >&2; exit 7");
  const run = start(harness);
  const { status, out } = await run.ended;
  assert.match(out, /bash: exit status 7: [^]*broken/);
  assert.equal(status, 1, out);
  assertGone(run, harness);
});

for (const language of ["java", "csharp"]) {
  test(`a changed ${language} source stops the run before anything starts`, async (t) => {
    const harness = await harnessWith(t, language, "true");
    const log = join(harness.dir, "docker.log");
    const env = { PATH: dockerInFront(harness.dir, `echo "$*" >> '${log}'\nexec "$REAL" "$@"`) };
    const calls = () => readFileSync(log, "utf8");

    writeFileSync(join(harness.source, "Example"), "changed\n");
    const changed = await start(harness, env).ended;
    assert.match(changed.out, new RegExp(`FAILED  ${language}: .* is not commit .*:\n  Example\n`));
    assert.equal(changed.status, 1, changed.out);
    assert.doesNotMatch(calls(), /^(run|compose|exec|create|start) /m);
    assert.deepEqual(readdirSync(harness.temporary), []);

    // The same run with the right source does compile it.
    writeFileSync(join(harness.source, "Example"), "unchanged\n");
    const right = await start(harness, env).ended;
    assert.equal(right.status, 0, right.out);
    assert.match(calls(), /^exec signxline-conformance-\S+ bash \/harness\/build.sh$/m);
  });
}

test("a setting of somebody's own in the source stops the run", async (t) => {
  const harness = await harnessWith(t, "node", "true");
  const pins = join(harness.copy, "pins.toml");
  writeFileSync(pins, readFileSync(pins, "utf8").replace("added = []", 'added = ["config.json"]'));
  writeFileSync(join(harness.source, "config.json"), "{}");
  const { status, out } = await start(harness).ended;
  assert.match(out, /FAILED  node: .*:\n  config.json\n/);
  assert.equal(status, 1);
});
