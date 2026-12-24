import assert from "node:assert/strict";
import { chmodSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { readCheckout } from "./checkout.mjs";
import { checkout, commitAll, folder } from "./fixture.mjs";

test("whatever goes into the image counts, and nothing else", async (t) => {
  const root = join(folder(t), "checkout");
  const commit = checkout(root);
  const before = await readCheckout(root);
  assert.match(before.content, /^[0-9a-f]{64}$/);
  assert.deepEqual([before.commit, before.changed], [commit, false]);

  // Neither committed nor not.
  mkdirSync(join(root, "docs"));
  writeFileSync(join(root, "docs/new.md"), "");
  for (const path of ["crates/one/fuzz/x", "crates/one/target/x"]) {
    mkdirSync(join(root, path, ".."), { recursive: true });
    writeFileSync(join(root, path), "");
  }
  assert.deepEqual(await readCheckout(root), before);
  const later = commitAll(root);
  assert.deepEqual(await readCheckout(root), { ...before, commit: later });

  const file = join(root, "crates/one/lib.rs");
  const seen = new Set([before.content]);
  for (const change of [
    () => writeFileSync(file, "changed"),
    () => chmodSync(file, 0o755),
    () => writeFileSync(join(root, "crates/one/new.rs"), ""),
    // Git ignores it, but Docker doesn't.
    () => writeFileSync(join(root, "crates/one/debug.log"), ""),
    () => writeFileSync(join(root, "Dockerfile"), "FROM other"),
    () => rmSync(file),
  ]) {
    change();
    const { content, changed } = await readCheckout(root);
    assert.equal(changed, true);
    assert.ok(!seen.has(content), String(change));
    seen.add(content);
  }
});

test("without a repository there is no answer", async (t) => {
  await assert.rejects(readCheckout(folder(t)));
});
