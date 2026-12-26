import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { addSettings } from "./added.mjs";
import { folder } from "./fixture.mjs";
import { parsePins } from "./pins.mjs";

const pins = parsePins(readFileSync(fileURLToPath(new URL("../pins.toml", import.meta.url)), "utf8"));

function folders(t) {
  const [source, trust] = [folder(t), folder(t)];
  mkdirSync(join(source, "app"));
  writeFileSync(join(source, "app/ds_config_sample.py"), "the sample\n");
  writeFileSync(join(trust, "app.key"), "the run's key\n");
  return { source, trust };
}

test("every file that pins.toml lists for Python is made", async (t) => {
  const { source, trust } = folders(t);
  await addSettings(source, pins.sources.python.added, trust);
  assert.equal(readFileSync(join(source, "app/private.key"), "utf8"), "the run's key\n");
  assert.equal(readFileSync(join(source, "app/ds_config.py"), "utf8"), "the sample\n");
});

test("a file that nothing makes, or that is there already, is an error", async (t) => {
  const { source, trust } = folders(t);
  await assert.rejects(addSettings(source, ["app/other.py"], trust), /lists app\/other\.py, which nothing here makes/);
  writeFileSync(join(source, "app/private.key"), "somebody's own");
  await assert.rejects(addSettings(source, ["app/private.key"], trust), /EEXIST/);
  assert.equal(readFileSync(join(source, "app/private.key"), "utf8"), "somebody's own");
});

test("runner settings stay readable in Docker even with a private umask", async t => {
  const { statSync } = await import("node:fs");
  const { source, trust } = folders(t);
  const old = process.umask(0o077);
  try {
    await addSettings(source, pins.sources.python.added, trust);
    for (const file of pins.sources.python.added) assert.ok(statSync(join(source, file)).mode & 4);
  } finally {
    process.umask(old);
  }
});
