import assert from "node:assert/strict";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { start } from "./fixture.mjs";
import { CLIENT, assertGone, harnessWith } from "./run-fixture.mjs";

test("a run reaches signxline on 443, passes and leaves nothing", async (t) => {
  const harness = await harnessWith(t, "node", `
    test "$(cat /source/Example)" = unchanged
    if echo x > /source/Example || echo x > /source/new; then echo "the source can be written"; exit 1; fi 2>/dev/null
    test ! -e /source/.git
    ${CLIENT}`);
  const run = start(harness);
  const { status, out } = await run.ended;
  assert.match(out, /^node: the source is commit [0-9a-f]{40}, unchanged$/m);
  assert.match(out, /^isolation: checked for client, gotenberg, node, server, signer\nnode: built$/m);
  assert.match(out, /node 13 .*pass/);
  assert.equal(status, 0, out);
  assertGone(run, harness);
});

test("the settings of an example are beside its source before it runs, and in the report", async (t) => {
  const harness = await harnessWith(t, "python", `
    cmp /source/app/private.key /trust/app.key
    test "$(cat /source/app/ds_config.py)" = "the sample"
    if echo x > /source/app/ds_config.py; then echo "the source can be written"; exit 1; fi 2>/dev/null`,
  { "app/ds_config_sample.py": "the sample\n" });
  const { status, out } = await start(harness).ended;
  assert.match(out, /^python: the source is commit [0-9a-f]{40}, unchanged$/m);
  assert.match(out, /^python: built$/m);
  assert.equal(status, 0, out);
  const report = JSON.parse(readFileSync(join(harness.cache, "report/report.json"), "utf8"));
  assert.deepEqual(report.sources[0].added, ["app/private.key", "app/ds_config.py"]);
  // Only the run's own copy gets them.
  assert.deepEqual(readdirSync(join(harness.source, "app")), ["ds_config_sample.py"]);
});

test("a file that comes with the settings, and isn't one of them, stops the run", async (t) => {
  const harness = await harnessWith(t, "python", "true", { "app/ds_config_sample.py": "the sample\n" });
  const file = join(harness.copy, "lib/added.mjs");
  const text = readFileSync(file, "utf8");
  const more = text.replace("  for (const file of added) {", '  await writeFile(join(source, "app/more.py"), "");\n$&');
  assert.notEqual(more, text);
  writeFileSync(file, more);
  const run = start(harness);
  const { status, out } = await run.ended;
  assert.match(out, /FAILED  python: .* is not commit .*:\n  app\/more\.py\n/, out);
  assert.doesNotMatch(out, /isolation: checked|python: built/);
  assert.equal(status, 1);
  assertGone(run, harness);
});
