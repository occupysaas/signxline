import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, unlinkSync, writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { checkSource, fetchSource, overNetwork } from "./source.mjs";

// As the machine's own settings could change what a commit holds.
const env = {
  PATH: process.env.PATH,
  GIT_CONFIG_GLOBAL: "/dev/null",
  GIT_CONFIG_NOSYSTEM: "1",
  GIT_AUTHOR_NAME: "Test",
  GIT_AUTHOR_EMAIL: "test@example.test",
  GIT_COMMITTER_NAME: "Test",
  GIT_COMMITTER_EMAIL: "test@example.test",
};
const git = (dir, ...args) =>
  execFileSync("git", ["-C", dir, ...args], { env, encoding: "utf8", stdio: "pipe" }).trim();

function commit(dir) {
  git(dir, "add", "-A");
  git(dir, "commit", "-q", "-m", "test");
  return git(dir, "rev-parse", "HEAD");
}

// A repository like the pinned ones, checked out at `commit`.
function repository(t) {
  const dir = mkdtempSync(join(tmpdir(), "conformance-source-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  git(dir, "init", "-q");
  mkdirSync(join(dir, "src/deep"), { recursive: true });
  writeFileSync(join(dir, "src/Main.java"), "class Main {}\n");
  writeFileSync(join(dir, "src/deep/Program.cs"), "class Program {}\r\n");
  writeFileSync(join(dir, "run.sh"), "#!/bin/sh\n", { mode: 0o755 });
  symlinkSync("src/Main.java", join(dir, "link"));
  writeFileSync(join(dir, ".gitignore"), "ignored/\n*.log\nappsettings.json\n");
  return { dir, commit: commit(dir) };
}
const unexpected = async (r, allowed = []) => (await checkSource(r.dir, r.commit, allowed)).unexpected;

test("an unchanged checkout passes", async (t) => {
  const r = repository(t);
  assert.deepEqual(await checkSource(r.dir, r.commit, []), { ok: true, unexpected: [] });
});

test("a changed, an added, an ignored and a removed file are found", async (t) => {
  const r = repository(t);
  writeFileSync(join(r.dir, "src/Main.java"), "class Main { }\n");
  writeFileSync(join(r.dir, "src/New.java"), "");
  writeFileSync(join(r.dir, "debug.log"), "");
  mkdirSync(join(r.dir, "ignored/more"), { recursive: true });
  writeFileSync(join(r.dir, "ignored/more/file"), "");
  unlinkSync(join(r.dir, "src/deep/Program.cs"));
  const result = await checkSource(r.dir, r.commit, []);
  assert.equal(result.ok, false);
  // Of a folder that isn't in the commit, only the folder is named.
  assert.deepEqual(result.unexpected, [
    "debug.log", "ignored/", "src/Main.java", "src/New.java", "src/deep/Program.cs",
  ]);
});

test("a file that is allowed may be added, but not a change of the commit's own", async (t) => {
  const r = repository(t);
  mkdirSync(join(r.dir, "config/other"), { recursive: true });
  writeFileSync(join(r.dir, "config/appsettings.json"), "{}");
  assert.deepEqual(await unexpected(r, ["config/appsettings.json"]), ["config/other/"]);
  rmSync(join(r.dir, "config/other"), { recursive: true });
  assert.deepEqual(await unexpected(r, ["config/appsettings.json"]), []);
  assert.deepEqual(await unexpected(r, ["config/appsettings"]), ["config/appsettings.json"]);

  writeFileSync(join(r.dir, "src/Main.java"), "other");
  assert.deepEqual(await unexpected(r, ["config/appsettings.json", "src/Main.java"]), ["src/Main.java"]);
});

test("something else in the place of an allowed file is found", async (t) => {
  const r = repository(t);
  symlinkSync("/etc/passwd", join(r.dir, "allowed"));
  assert.deepEqual(await unexpected(r, ["allowed"]), ["allowed"]);
  unlinkSync(join(r.dir, "allowed"));
  mkdirSync(join(r.dir, "allowed"));
  assert.deepEqual(await unexpected(r, ["allowed"]), ["allowed/"]);
});

test("modes, links and folders count", async (t) => {
  const r = repository(t);
  chmodSync(join(r.dir, "run.sh"), 0o644);
  chmodSync(join(r.dir, "src/Main.java"), 0o755);
  assert.deepEqual(await unexpected(r), ["run.sh", "src/Main.java"]);
  chmodSync(join(r.dir, "run.sh"), 0o755);
  chmodSync(join(r.dir, "src/Main.java"), 0o644);

  unlinkSync(join(r.dir, "link"));
  symlinkSync("src/deep/Program.cs", join(r.dir, "link"));
  assert.deepEqual(await unexpected(r), ["link"]);
  // The same content, but no longer a link.
  unlinkSync(join(r.dir, "link"));
  writeFileSync(join(r.dir, "link"), "src/Main.java");
  assert.deepEqual(await unexpected(r), ["link"]);
  unlinkSync(join(r.dir, "link"));
  symlinkSync("src/Main.java", join(r.dir, "link"));

  // A link to a folder with the right files in it.
  const outside = mkdtempSync(join(tmpdir(), "conformance-source-"));
  t.after(() => rmSync(outside, { recursive: true }));
  writeFileSync(join(outside, "Program.cs"), "class Program {}\r\n");
  rmSync(join(r.dir, "src/deep"), { recursive: true });
  symlinkSync(outside, join(r.dir, "src/deep"));
  assert.deepEqual(await unexpected(r), ["src/deep", "src/deep/Program.cs"]);
});

test("the index and the settings of the repository decide nothing", async (t) => {
  const r = repository(t);
  git(r.dir, "update-index", "--assume-unchanged", "src/Main.java");
  writeFileSync(join(r.dir, "src/Main.java"), "changed");
  writeFileSync(join(r.dir, ".git/info/exclude"), "hidden\n");
  writeFileSync(join(r.dir, "hidden"), "");
  writeFileSync(join(r.dir, "staged"), "");
  git(r.dir, "add", "-f", "staged");
  git(r.dir, "config", "core.fileMode", "false");
  git(r.dir, "config", "core.autocrlf", "true");
  chmodSync(join(r.dir, "run.sh"), 0o644);
  assert.equal(git(r.dir, "status", "--porcelain"), "A  staged");
  assert.deepEqual(await unexpected(r), ["hidden", "run.sh", "src/Main.java", "staged"]);
});

test("a later commit doesn't move the pin", async (t) => {
  const r = repository(t);
  writeFileSync(join(r.dir, "src/Main.java"), "changed");
  commit(r.dir);
  assert.deepEqual(await unexpected(r), ["src/Main.java"]);
});

test("another object in the place of a pinned one is refused", async (t) => {
  const r = repository(t);
  writeFileSync(join(r.dir, "src/Main.java"), "changed");
  const other = commit(r.dir);
  git(r.dir, "replace", r.commit, other);
  assert.equal(git(r.dir, "show", `${r.commit}:src/Main.java`), "changed");
  assert.deepEqual(await unexpected(r), ["src/Main.java"]);
  git(r.dir, "replace", "-d", r.commit);

  // The same by hand: the file of the pinned commit holds the other one.
  const object = (id) => join(r.dir, ".git/objects", id.slice(0, 2), id.slice(2));
  const content = readFileSync(object(other));
  rmSync(object(r.commit), { force: true });
  writeFileSync(object(r.commit), content);
  await assert.rejects(checkSource(r.dir, r.commit, []), /is not what its ID says|hash mismatch|corrupt/);
});

test("a submodule is found when it holds something", async (t) => {
  const r = repository(t);
  git(r.dir, "update-index", "--add", "--cacheinfo", `160000,${r.commit},module`);
  git(r.dir, "commit", "-q", "-m", "module");
  r.commit = git(r.dir, "rev-parse", "HEAD");
  assert.deepEqual(await unexpected(r), []);
  mkdirSync(join(r.dir, "module"));
  assert.deepEqual(await unexpected(r), []);
  writeFileSync(join(r.dir, "module/file"), "");
  assert.deepEqual(await unexpected(r), ["module/file"]);
});

test("a commit that isn't there, or no repository, is an error and no result", async (t) => {
  const r = repository(t);
  await assert.rejects(checkSource(r.dir, "0".repeat(40), []), /0000/);
  await assert.rejects(checkSource(r.dir, "HEAD", []), /not a commit ID/);
  await assert.rejects(checkSource(r.dir, r.commit.slice(0, 12), []), /not a commit ID/);
  rmSync(join(r.dir, ".git"), { recursive: true });
  await assert.rejects(checkSource(r.dir, r.commit, []));
});

test("fetching gives the bytes of the commit, whatever git would convert", async (t) => {
  const r = repository(t);
  writeFileSync(join(r.dir, ".gitattributes"), "*.cs text eol=lf\n*.java text eol=crlf\n");
  r.commit = commit(r.dir);
  const target = join(mkdtempSync(join(tmpdir(), "conformance-source-")), "java");
  t.after(() => rmSync(join(target, ".."), { recursive: true }));

  assert.equal(await fetchSource(target, r.dir, r.commit), "fetched");
  assert.equal(readFileSync(join(target, "src/Main.java"), "utf8"), "class Main {}\n");
  assert.deepEqual(await checkSource(target, r.commit, []), { ok: true, unexpected: [] });
  assert.equal(await fetchSource(target, r.dir, r.commit), "there already");

  // A changed one is replaced as a whole.
  writeFileSync(join(target, "src/Main.java"), "changed");
  writeFileSync(join(target, "added"), "");
  assert.equal(await fetchSource(target, r.dir, r.commit), "fetched");
  assert.deepEqual(await checkSource(target, r.commit, []), { ok: true, unexpected: [] });
});

test("a download is tried again when the network failed, and only then", async () => {
  const tries = async (...errors) => {
    const waits = [];
    let count = 0;
    const result = await overNetwork(async () => {
      const error = errors[count++];
      if (error) throw new Error(error);
      return "here";
    }, async (ms) => waits.push(ms)).catch((error) => error.message);
    return [result, count, waits.length];
  };
  const down = "fatal: unable to access 'https://github.com/x/': Failed to connect to github.com port 443 after 135733 ms";
  const busy = "fatal: unable to access 'https://github.com/x/': The requested URL returned error: 503";
  const missing = "fatal: remote error: upload-pack: not our ref";
  assert.deepEqual(await tries(), ["here", 1, 0]);
  assert.deepEqual(await tries(down, busy), ["here", 3, 2]);
  assert.deepEqual(await tries(down, down, down), [down, 3, 2]);
  assert.deepEqual(await tries(missing), [missing, 1, 0]);
});
