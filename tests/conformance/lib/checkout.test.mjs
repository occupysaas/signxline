import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { readCheckout, recipeOf } from "./checkout.mjs";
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

test("a new file is a change, whatever the settings say", async (t) => {
  const root = join(folder(t), "checkout");
  checkout(root);
  execFileSync("git", ["-C", root, "config", "status.showUntrackedFiles", "no"]);
  writeFileSync(join(root, "crates/one/new.rs"), "");
  assert.equal((await readCheckout(root)).changed, true);
});

test("a .dockerignore that can't be followed exactly is refused", async (t) => {
  const root = join(folder(t), "checkout");
  checkout(root);
  const file = join(root, ".dockerignore");
  const text = readFileSync(file, "utf8");
  // Its spaces don't count for Docker either.
  const { content } = await readCheckout(root);
  writeFileSync(file, text.replace("!crates\n", "!crates  \n"));
  writeFileSync(join(root, "crates/one/lib.rs"), "changed");
  const spaces = (await readCheckout(root)).content;
  writeFileSync(join(root, "crates/one/lib.rs"), "changed again");
  assert.notEqual((await readCheckout(root)).content, spaces);
  assert.notEqual(spaces, content);

  for (const [line, changed] of [
    ["!apps/desk*", text.replace("*\n", "*\n!apps/desk*\n")],
    ["!crate?", text.replace("*\n", "*\n!crate?\n")],
    ["!crate[s]", text.replace("*\n", "*\n!crate[s]\n")],
    ["!/crates", text.replace("*\n", "*\n!/crates\n")],
    ["!./crates", text.replace("*\n", "*\n!./crates\n")],
    ["!crates/one/fuzz/keep.rs", `${text}!crates/one/fuzz/keep.rs\n`],
    ["!crates/*/fuzz/keep.rs", `${text}!crates/*/fuzz/keep.rs\n`],
    ["../x", `${text}../x\n`],
    // Without the first `*` everything goes into the image.
    ["!Cargo.toml", text.replace("*\n", "")],
  ]) {
    assert.notEqual(changed, text);
    writeFileSync(file, changed);
    await assert.rejects(readCheckout(root), (error) => error.message.includes(`.dockerignore: "${line}"`), line);
  }
});

for (const name of [".containerignore", "Dockerfile.dockerignore", "Dockerfile.containerignore", "Containerfile"]) {
  test(`${name}, which an engine would prefer, is refused`, async (t) => {
    const root = join(folder(t), "checkout");
    checkout(root);
    writeFileSync(join(root, name), "");
    await assert.rejects(readCheckout(root), (error) => error.message.includes(`${name} `));
  });
}

test("without a repository there is no answer", async (t) => {
  await assert.rejects(readCheckout(folder(t)));
});

test("the list of a language's packages is a part of its image", async (t) => {
  const file = join(folder(t), "Dockerfile");
  writeFileSync(file, "FROM scratch\n");
  const seen = [await recipeOf(file, "commit")];
  for (const list of ["", "a==1\n", "a==2\n"]) {
    writeFileSync(join(file, "../packages.lock"), list);
    seen.push(await recipeOf(file, "commit"));
  }
  assert.equal(new Set(seen).size, 4);
  assert.equal(await recipeOf(file, "commit"), seen[3]);
});

test("a full report covers product, harness and validators but excludes its own cache", async t => {
  const root = join(folder(t), "checkout");
  checkout(root);
  const content = async () => (await readCheckout(root, true)).content;
  const seen = [await content()];
  for (const file of ["crates/one/lib.rs", "tests/conformance/run.mjs", "tests/validators/validate.sh"]) {
    mkdirSync(join(root, file, ".."), { recursive: true });
    writeFileSync(join(root, file), "changed");
    seen.push(await content());
  }
  assert.equal(new Set(seen).size, seen.length);
  mkdirSync(join(root, "tests/conformance/.cache"));
  writeFileSync(join(root, "tests/conformance/.cache/report.json"), "new");
  assert.equal(await content(), seen.at(-1));
});
