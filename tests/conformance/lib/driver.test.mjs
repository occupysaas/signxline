// The driver's caller, with a `docker` that only says what a test wants.

import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { driverOf } from "./driver.mjs";
import { dockerInFront, folder } from "./fixture.mjs";
import { hide } from "./secrets.mjs";

// Calls a driver that prints `output` and goes on with `then`. Gives the error
// and the log as they would be kept.
async function call(t, output, then = "exit 0", timeout = 5000) {
  const dir = folder(t);
  writeFileSync(join(dir, "output"), output);
  const before = process.env.PATH;
  process.env.PATH = dockerInFront(dir, `cat '${join(dir, "output")}'\n${then}`);
  t.after(() => (process.env.PATH = before));
  const lines = [];
  const run = driverOf("container", 5, { account: "a", token: "4711-token-4711", log: (line) => lines.push(line), timeout });
  const error = await run({}).then(() => null, (error) => error);
  return { error, log: hide(lines.join("\n")) };
}

test("the secrets of a returned link are removed, however the driver ends", async (t) => {
  const link = (n) => `https://x.example.test/view/Aa${n}bcdefgh/Zz${n}yxwvut/?ticket=Qq${n}rstuvw&n=1`;
  const cases = {
    "a pass": [1, (url) => JSON.stringify({ url, data: {} }), "exit 0", null],
    "a status": [2, (url) => JSON.stringify({ url, data: {} }), "exit 3", /ended with status 3/],
    "an error": [3, (url) => JSON.stringify({ url, error: "no" }), "exit 1", /the example failed: no/],
    "a line after it": [4, (url) => `${JSON.stringify({ url, data: {} })}\nmore`, "exit 0", /gave no answer/],
  };
  for (const [what, [n, answer, then, message]] of Object.entries(cases)) {
    const parts = `Aa${n}bcdefgh Zz${n}yxwvut Qq${n}rstuvw`;
    const { error, log } = await call(t, `${parts}\n${answer(link(n))}\n`, then);
    assert.match(String(error?.message ?? null), message ?? /^null$/, what);
    for (const part of parts.split(" ")) {
      assert.ok(!log.includes(part), `${what}: ${log}`);
    }
  }
});

test("a link without a secret, or one that is none, fails nothing", async (t) => {
  for (const url of ["https://x.example.test/", "https://x.example.test/s/", "https://x.example.test/a?b=%20%20%20%20%20%20", "/none",
    "https://x.example.test/removed"]) {
    const { error, log } = await call(t, JSON.stringify({ url, data: {} }));
    assert.equal(error, null, url);
    assert.match(log, /"data":\{\}/);
  }
  // The names of signxline's own pages are ordinary words.
  await call(t, JSON.stringify({ url: "https://x.example.test/signing/view/Bb9cdefgh", data: {} }));
  assert.equal(hide("waits for Plan 1.5 (signing)"), "waits for Plan 1.5 (signing)");
});

test("what a driver said before it took too long is in the log, without its secrets", async (t) => {
  const url = "https://x.example.test/view/Cc8defghij";
  const said = `first Cc8defghij\n${JSON.stringify({ url, data: {} })}\n`;
  const { error, log } = await call(t, said, "echo last >&2; exec sleep 30", 500);
  assert.match(error.message, /no end after 0.5 s/);
  assert.match(log, /^first \[removed\]$/m);
  assert.match(log, /^last$/m);
});
