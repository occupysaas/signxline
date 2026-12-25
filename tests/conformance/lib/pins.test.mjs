import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { LANGUAGES, parsePins } from "./pins.mjs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const pins = read("../pins.toml");

test("the pins of this repository are read", () => {
  const { sources, images } = parsePins(pins);
  assert.deepEqual(Object.keys(sources), LANGUAGES);
  assert.deepEqual(sources.python.added, ["app/private.key", "app/ds_config.py"]);
  // The image that people run, and that `make test-convert` tests.
  assert.ok(read("../../../examples/compose.yaml").includes(`image: ${images.gotenberg}\n`));
});

test("a pin that is none is refused", () => {
  const change = (from, to) => {
    assert.notEqual(pins.replace(from, to), pins, from);
    return () => parsePins(pins.replace(from, to));
  };
  const node = "https://github.com/docusign/code-examples-node";
  for (const other of [
    "https://demo.docusign.net/x", "http://github.com/docusign/x", "https://github.com.example.test/a/b",
    "https://github.com@example.test/a/b", "git@github.com:docusign/x", "/tmp/x",
  ]) {
    assert.throws(change(node, other), /\[node\] repository/);
  }
  assert.throws(change("079c5eb22f931932bc4480d14843071d3a3f2d01", "main"), /\[node\] commit/);
  assert.throws(change('"app/private.key"', '"../private.key"'), /\[python\] added/);
  assert.throws(change('"app/private.key"', '"/private.key"'), /\[python\] added/);
  assert.throws(change(/(?<=gotenberg:.*)@sha256:/, ":"), /\[images\] gotenberg/);
  assert.throws(change(/(?<=node:.*)@sha256:/, ":"), /\[images\] node/);
  assert.throws(change("[java]", "[jav]"), /\[java\]/);
});

test("the pinned tests of the suites are read by scenario", () => {
  const without = pins.replace(/(\[csharp\][^[]*?)tests = .*\n/, "$1");
  const add = (line) => parsePins(without.replace("[csharp]\n", `[csharp]\n${line}\n`)).sources.csharp.tests;
  assert.deepEqual(add('tests = ["1 one test", "1 another", "10 values"]'), {
    1: ["one test", "another"],
    10: ["values"],
  });
  assert.deepEqual(parsePins(without).sources.csharp.tests, {});
  for (const value of ['"1 one"', '["3 a driver only"]', '["1"]', '["1 "]', '["one"]', '["2 a", "2 a"]', "[1]"]) {
    assert.throws(() => add(`tests = ${value}`), /\[csharp\] tests/, value);
  }
});

test("what this reader doesn't know is refused, not skipped", () => {
  for (const line of ["key", "a = 1", "a = 'x'", "a = [\"x\"", "[[node]]", "a.b = \"x\""]) {
    assert.throws(() => parsePins(`${pins}\n${line}\n`), /pins.toml, line \d+/, line);
  }
  assert.throws(() => parsePins(`${pins}\n[node]\n`), /line \d+/);
});
