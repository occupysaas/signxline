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
    assert.ok(pins.includes(from), from);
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
  assert.throws(change("@sha256:", ":"), /\[images\] gotenberg/);
  assert.throws(change("[java]", "[jav]"), /\[java\]/);
});

test("what this reader doesn't know is refused, not skipped", () => {
  for (const line of ["key", "a = 1", "a = 'x'", "a = [\"x\"", "[[node]]", "a.b = \"x\""]) {
    assert.throws(() => parsePins(`${pins}\n${line}\n`), /pins.toml, line \d+/, line);
  }
  assert.throws(() => parsePins(`${pins}\n[node]\n`), /line \d+/);
});
