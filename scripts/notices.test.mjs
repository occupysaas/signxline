import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import { checkContractNotice, withoutOwn } from "./notices.mjs";

const read = (name) => readFileSync(new URL(`../${name}`, import.meta.url), "utf8");
const contract = "# The Licence\n#\n# Copyright A\n#\n# Do this\n# and that.\ndefinitions:\n  # not this\n";

test("NOTICE has the whole licence of the contract's names", () => {
  checkContractNotice(read("NOTICE"), read("api/esignature.yaml"));
});

test("another indent and other line ends are the same notice", () => {
  checkContractNotice("1. x\r\n     The Licence\r\n\r\n     Copyright A\r\n\r\n     Do this and\r\n     that.\r\n", contract);
});

test("a notice that lacks a part is refused", () => {
  assert.throws(() => checkContractNotice("The Licence Copyright A Do this", contract), /NOTICE doesn't have/);
});

test("a contract without a notice is refused", () => {
  assert.throws(() => checkContractNotice("x", "definitions:\n"), /begins with no licence/);
});

test("only this repository's crates are left out", () => {
  const crates = [["signxline"], ["signxline-pdf"], ["signxline-x", "registry"], ["signxliner"], ["serde", "registry"]].map(
    ([name, source = null]) => ({ name, source }),
  );
  const found = withoutOwn({
    crates: crates.map((crate) => ({ package: crate })),
    licenses: [{ id: "MIT", used_by: crates.map((crate) => ({ crate })) }],
  });
  const left = ["signxline-x", "signxliner", "serde"];
  assert.deepEqual(found.crates.map((crate) => crate.package.name), left);
  assert.deepEqual(found.licenses[0].used_by.map((use) => use.crate.name), left);
});
