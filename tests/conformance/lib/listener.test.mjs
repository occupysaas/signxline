import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { test } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("listener.mjs", import.meta.url));

const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
};

// Whether the process ends. After five minutes it counts as hanging and is
// ended, so that a failing test leaves nothing.
async function gone(pid) {
  for (let i = 0; i < 3000 && alive(pid); i++) {
    await sleep(100);
  }
  if (!alive(pid)) {
    return true;
  }
  process.kill(pid, "SIGKILL");
  return false;
}

async function start(t, ...node) {
  const child = spawn(process.execPath, [...node, script], { stdio: ["pipe", "pipe", "inherit"] });
  t.after(() => child.kill("SIGKILL"));
  await once(child.stdout, "data");
  return child;
}

test("the listener ends when its input is closed", async (t) => {
  const child = await start(t);
  await sleep(200);
  assert.ok(alive(child.pid), "it ended by itself");
  child.stdin.end();
  assert.ok(await gone(child.pid));
});

// `kill -9` gives the harness no chance to stop it. It runs detached, so
// nothing else would.
test("the listener ends with a harness that is killed", async (t) => {
  const parent = `
    import("node:child_process").then(({ spawn }) => {
      const child = spawn(process.execPath, [${JSON.stringify(script)}], { detached: true, stdio: "pipe" });
      child.stdout.once("data", () => console.log(child.pid));
    });`;
  const harness = spawn(process.execPath, ["-e", parent], { stdio: ["ignore", "pipe", "inherit"] });
  t.after(() => harness.kill("SIGKILL"));
  const [line] = await once(harness.stdout, "data");
  const pid = Number(line.toString().trim());
  assert.ok(alive(pid));
  harness.kill("SIGKILL");
  assert.ok(await gone(pid), "the listener still runs");
});

// Time passes ten thousand times as fast here.
test("the listener ends after an hour in any case", async (t) => {
  const fast = "const later = setTimeout; globalThis.setTimeout = (act, ms) => later(act, ms / 10000);";
  const child = await start(t, "--import", `data:text/javascript,${encodeURIComponent(fast)}`);
  assert.ok(await gone(child.pid), "it has no end of its own");
});
