import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { test } from "node:test";
import { matrix } from "./harness-ci.mjs";
import { LANGUAGES } from "./pins.mjs";

test("the harness matrix runs every test file once, including new files", () => {
  const files = readdirSync(import.meta.dirname).filter(name => name.endsWith(".test.mjs"));
  const runs = files.filter(name => /^run[.-]/.test(name));
  assert.ok(runs.length >= 6);
  files.push("future.test.mjs", "run-future.test.mjs");
  const jobs = matrix(files);
  assert.deepEqual(jobs.flatMap(job => job.files).sort(), files.sort());
  for (const file of [...runs, "run-future.test.mjs", "network.test.mjs"]) {
    const job = jobs.find(job => job.files.includes(file));
    assert.equal(job.server, true);
    assert.deepEqual(job.files, [file]);
  }
  for (const language of LANGUAGES) {
    assert.deepEqual(jobs.find(job => job.language === language).files, [language + ".test.mjs"]);
  }
});
