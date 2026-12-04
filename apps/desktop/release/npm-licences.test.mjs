import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import { checkLockFile } from "./npm-licences.mjs";

const ROOT = { name: "app", version: "0.0.0", license: "Apache-2.0" };

function lockFile(packages) {
  return JSON.stringify({ lockfileVersion: 3, packages: { "": ROOT, ...packages } });
}

function rejectedPaths(packages) {
  return checkLockFile(lockFile(packages)).rejected.map(({ path }) => path);
}

// Whether a lock file with one package of this licence passes.
function passes(license) {
  return rejectedPaths({ "node_modules/a": { version: "1.0.0", license } }).length === 0;
}

test("accepts_the_listed_licences", () => {
  for (const licence of [
    "Apache-2.0",
    "MIT",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "Unicode-3.0",
    "MPL-2.0",
    "MIT OR GPL-3.0",
    "GPL-3.0 OR MIT",
    "(MIT AND Zlib)",
    // AND binds tighter than OR.
    "MIT OR GPL-3.0 AND GPL-2.0",
  ]) {
    assert.equal(passes(licence), true, licence);
  }
});

test("rejects_what_is_not_listed", () => {
  for (const licence of [
    "BlueOak-1.0.0",
    "GPL-3.0",
    "MIT AND GPL-3.0",
    "(MIT OR GPL-3.0) AND GPL-2.0",
    "Apache-2.0 WITH LLVM-exception",
  ]) {
    assert.equal(passes(licence), false, licence);
  }
});

test("rejects_a_missing_or_unreadable_licence", () => {
  for (const licence of [
    undefined,
    null,
    { type: "MIT" },
    ["MIT"],
    "",
    "SEE LICENSE IN x",
    "UNLICENSED",
    "MIT OR",
    "MIT Zlib",
    "(MIT",
    "MIT)",
    "MIT OR SEE LICENSE IN x",
  ]) {
    assert.equal(passes(licence), false, JSON.stringify(licence));
  }
});

test("counts_dev_and_optional_packages", () => {
  const bad = { version: "1.0.0", license: "GPL-3.0" };
  const packages = {
    "node_modules/dev": { ...bad, dev: true },
    "node_modules/optional": { ...bad, optional: true },
    "node_modules/a/node_modules/nested": bad,
    "node_modules/link": { link: true, license: "MIT" },
    "node_modules/good": { version: "1.0.0", license: "MIT" },
  };
  assert.equal(checkLockFile(lockFile(packages)).checked, 5);
  assert.deepEqual(rejectedPaths(packages), [
    "node_modules/dev",
    "node_modules/optional",
    "node_modules/a/node_modules/nested",
    "node_modules/link",
  ]);
});

test("skips_only_the_root_package", () => {
  const bad = { version: "1.0.0", license: "UNLICENSED" };
  const good = { version: "1.0.0", license: "MIT" };
  assert.deepEqual(rejectedPaths({ "": bad, "node_modules/a": good }), []);
  assert.deepEqual(rejectedPaths({ "": bad, "packages/a": bad }), ["packages/a"]);
});

test("refuses_a_file_without_packages_or_of_another_version", () => {
  const packages = { "node_modules/a": { version: "1.0.0", license: "MIT" } };
  for (const text of [
    "",
    "{}",
    "null",
    JSON.stringify({ lockfileVersion: 3 }),
    JSON.stringify({ lockfileVersion: 3, packages: {} }),
    lockFile({}),
    JSON.stringify({ lockfileVersion: 2, packages }),
  ]) {
    assert.throws(() => checkLockFile(text), Error, text);
  }
});

test("command_sets_the_exit_code", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "npm-licences-"));
  t.after(() => rmSync(dir, { recursive: true }));
  const script = fileURLToPath(new URL("npm-licences.mjs", import.meta.url));
  const file = join(dir, "package-lock.json");
  const run = (packages) => {
    writeFileSync(file, lockFile(packages));
    return spawnSync(process.execPath, [script, file], { encoding: "utf8" });
  };

  const good = run({ "node_modules/a": { version: "1.0.0", license: "MIT" } });
  assert.equal(good.status, 0, good.stderr);
  assert.equal(good.stderr, "");
  // Shows that the check ran: a script that does nothing exits with 0 too.
  assert.match(good.stdout, /1 packages/);

  const bad = run({
    "node_modules/a": { version: "1.2.3", license: "GPL-3.0" },
    "node_modules/b": { version: "4.5.6" },
  });
  assert.equal(bad.status, 1);
  const lines = bad.stderr.trimEnd().split("\n");
  assert.equal(lines.length, 2, bad.stderr);
  assert.match(lines[0], /^node_modules\/a 1\.2\.3: .*GPL-3\.0$/);
  assert.match(lines[1], /^node_modules\/b 4\.5\.6: no licence .*npm 9/);
});
