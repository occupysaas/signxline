import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { docker, dockerInFront, folder, leftovers, start } from "./fixture.mjs";
import { CLIENT, assertGone, harnessWith } from "./run-fixture.mjs";

// The names of the volumes of a run's containers, also of those without a label.
function volumes(project) {
  const ids = docker("ps", "-a", "-q", "--filter", `label=com.docker.compose.project=${project}`).split("\n").filter(Boolean);
  const mounts = JSON.parse(docker("container", "inspect", ...ids)).flatMap((container) => container.Mounts);
  return mounts.filter((mount) => mount.Type === "volume").map((mount) => mount.Name);
}

test("stopped while an example runs: no container, network, volume or key is left", async (t) => {
  const harness = await harnessWith(t, "node", "sleep 300");
  const run = start(harness);
  await run.until("isolation: checked");
  const before = leftovers(run.project(), harness.temporary);
  // The temporary folder, five containers, two networks and the volumes.
  assert.ok(before.length >= 10, before.join());
  const [name] = readdirSync(harness.temporary);
  assert.equal(statSync(join(harness.temporary, name)).mode & 0o777, 0o700);
  assert.match(readFileSync(join(harness.temporary, name, "trust/app.key"), "utf8"), /PRIVATE KEY/);
  const used = volumes(run.project());
  assert.ok(used.length >= 2);

  run.child.kill("SIGINT");
  // Impatience changes nothing.
  setTimeout(() => run.child.kill("SIGINT"), 300);
  const { status } = await run.ended;
  assert.equal(status, 130);
  assertGone(run, harness);
  const all = docker("volume", "ls", "-q").split("\n");
  assert.deepEqual(used.filter((volume) => all.includes(volume)), []);
});

test("stopped at any other moment, too", async (t) => {
  const harness = await harnessWith(t, "node", "true");
  // Each signal comes with a call of `docker`, from the first container to the probe's.
  for (const [signal, status, call] of [
    ["SIGINT", 130, "run --rm"], ["SIGTERM", 143, "compose"], ["SIGHUP", 129, "network create"], ["SIGINT", 130, "exec"],
  ]) {
    const marker = join(harness.dir, `called-${call.replaceAll(" ", "-")}`);
    const front = folder(t);
    const PATH = dockerInFront(front, `case "$*" in "${call}"*) touch '${marker}'; kill -${signal} $PPID ;; esac\nexec "$REAL" "$@"`);
    const run = start(harness, { PATH });
    const result = await run.ended;
    assert.ok(statSync(marker));
    assert.equal(result.status, status, result.out);
    assertGone(run, harness);
  }
  // And the next run works.
  assert.equal((await start(harness).ended).status, 0);
});

test("two runs at once don't meet", async (t) => {
  // Another run's certificate, key or account would be refused.
  const harnesses = [await harnessWith(t, "node", CLIENT), await harnessWith(t, "node", CLIENT)];
  const runs = harnesses.map((harness) => start(harness));
  const results = await Promise.all(runs.map((run) => run.ended));
  for (const [i, { status, out }] of results.entries()) {
    assert.equal(status, 0, out);
    assertGone(runs[i], harnesses[i]);
  }
  assert.notEqual(runs[0].project(), runs[1].project());
});
