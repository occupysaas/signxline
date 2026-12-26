import assert from "node:assert/strict";
import test from "node:test";
import { pathToFileURL } from "node:url";
import { readFileSync } from "node:fs";

const read = path => readFileSync(new URL(path, import.meta.url), "utf8");

test("self-test rejects a missing failure, a wrong reason and a broken run", async () => {
  const { rejected } = await import("../selftest.mjs");
  assert.ok(rejected(1, "FAILED  wrong ID", /FAILED  wrong ID/));
  for (const code of [0, 2, 3, null]) assert.ok(!rejected(code, "FAILED  wrong ID", /FAILED  wrong ID/));
  assert.ok(!rejected(1, "FAILED  other", /FAILED  wrong ID/));
});

test("weekly issue accepts only known cells", () => {
  const script = read("../../../.github/workflows/conformance-weekly.yml");
  const body = script.match(/function validate\(cells\) \{[\s\S]*?\n          \}/)[0];
  const validate = Function(body + "\nreturn validate")();
  const cell = { language: "node", scenario: 5, result: "fail" };
  validate([cell]);
  for (const change of [{ scenario: 14 }, { scenario: "1" }, { language: "@all" }, { result: "bad" }, { log: "extra" }]) {
    assert.throws(() => validate([{ ...cell, ...change }]));
  }
});

test("CI joins reports from only one image", async () => {
  const { joinReports } = await import("./ci.mjs");
  const report = language => ({ mode: "dev", kind: "partial", image: "id", sources: [{ language }], cells: [{ language }] });
  const a = report("node"), b = report("java");
  assert.equal(joinReports([a,b]).cells.length, 2);
  assert.throws(() => joinReports([a, { ...b, image: "other" }]));
  assert.throws(() => joinReports([a, { ...b, mode: "prod" }]));
});

test("weekly recipes use the selected SDK and commit for every language", async t => {
  const { update } = await import("./weekly.mjs");
  const { parsePins, LANGUAGES } = await import("./pins.mjs");
  const { cpSync, mkdtempSync, rmSync } = await import("node:fs");
  const cwd = process.cwd();
  const dir = mkdtempSync("weekly-test-");
  t.after(() => {
    process.chdir(cwd);
    rmSync(dir, { recursive: true, force: true });
  });
  for (const path of ["pins.toml", ...LANGUAGES]) {
    cpSync(new URL("../" + path, import.meta.url), dir + "/" + path, { recursive: true });
  }
  process.chdir(dir);
  for (const [index, language] of LANGUAGES.entries()) {
    const commit = String(index).repeat(40);
    update(language, commit, "99.1.2");
    const pin = parsePins(readFileSync("pins.toml", "utf8")).sources[language];
    assert.equal(pin.commit, commit);
    assert.ok(pin.sdk.endsWith(" 99.1.2"));
    assert.ok(readFileSync(language + "/Dockerfile", "utf8").includes("99.1.2"));
  }
  assert.ok(readFileSync("csharp/Driver/Driver.csproj", "utf8").includes("[99.1.2]"));
});

test("all seven faults still apply to the current harness", async t => {
  const { cases, inject } = await import("../selftest.mjs");
  const { cpSync, mkdtempSync, rmSync } = await import("node:fs");
  assert.equal(cases.length, 7);
  for (const fault of cases) {
    const dir = mkdtempSync("fault-test-");
    t.after(() => rmSync(dir, { recursive: true, force: true }));
    const file = fault[3];
    for (const path of [file, "lib/results.mjs", "lib/pins.mjs"]) cpSync(new URL("../" + path, import.meta.url), dir + "/" + path);
    await inject(dir, fault);
    assert.notEqual(readFileSync(dir + "/" + file, "utf8"), read("../" + file));
    if (file.endsWith(".sh")) {
      const { required } = await import(pathToFileURL(dir + "/lib/results.mjs"));
      assert.deepEqual(required(1), [{ part: "suite", level: null }]);
    }
  }
});
