import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { dockerInFront, folder, start } from "./fixture.mjs";
import { assertGone, harnessWith } from "./run-fixture.mjs";

test("a Podman service that ends without a socket stops the run", async (t) => {
  const harness = await harnessWith(t, "node", "true");
  // Docker becomes Podman for this test. The run ends before that matters.
  const PATH = dockerInFront(harness.dir, `case "$1" in
    --version) echo "podman version 6" ;; *) exec "$REAL" "$@" ;;
  esac`);
  const pid = join(harness.dir, "pid");
  writeFileSync(join(harness.dir, "bin/podman"), `#!/bin/sh
    if [ "$1" = unshare ]; then exit; fi
    echo $$ > '${pid}'
    exit 1\n`, { mode: 0o755 });
  const run = start(harness, { PATH });
  const { status, out } = await run.ended;
  assert.match(out, /Podman's service .* no socket/);
  assert.equal(status, 2, out);
  assert.throws(() => process.kill(Number(readFileSync(pid, "utf8")), 0), /ESRCH/);
  assertGone(run, harness);
});

test("a folder for temporary files that is too long for Podman's socket is named", async (t) => {
  const harness = await harnessWith(t, "node", "true");
  const PATH = dockerInFront(
    harness.dir, 'if [ "$1" = --version ]; then echo "podman version 6"; else exec "$REAL" "$@"; fi',
  );
  writeFileSync(join(harness.dir, "bin/podman"), "#!/bin/sh\nexit 0\n", { mode: 0o755 });
  harness.temporary = join(harness.dir, "long".repeat(15));
  mkdirSync(harness.temporary);
  const run = start(harness, { PATH });
  const { status, out } = await run.ended;
  assert.ok(out.includes(`${harness.temporary}, has too long a path for the socket`), out);
  assert.match(out, /Set TMPDIR to a shorter one/);
  assert.equal(status, 2, out);
  assertGone(run, harness);
});

test("Podman as root is refused", async (t) => {
  const harness = await harnessWith(t, "node", "true");
  const PATH = dockerInFront(
    harness.dir, 'if [ "$1" = --version ]; then echo "podman version 6"; else exec "$REAL" "$@"; fi',
  );
  const script = "#!/bin/sh\necho 'Error: please use unshare with rootless' >&2\nexit 125\n";
  writeFileSync(join(harness.dir, "bin/podman"), script, { mode: 0o755 });
  const { status, out } = await start(harness, { PATH }).ended;
  assert.match(out, /Podman as root .*\n.*please use unshare with rootless/);
  assert.equal(status, 2, out);
});

test("a Docker that would ignore the isolation is refused", async (t) => {
  const harness = await harnessWith(t, "node", "true");
  for (const answer of ["echo 26.1.4", "echo 27.5.1", "echo dev", "true", "exit 1"]) {
    const PATH = dockerInFront(folder(t), `case "$1" in
      --version) echo "Docker version 29.0.0" ;; version) ${answer} ;; build) exit 1 ;; *) exec "$REAL" "$@" ;;
    esac`);
    for (const command of ["prepare", "run"]) {
      const { status, out } = await start(harness, { PATH }, command).ended;
      assert.match(out, /^Docker 28 or later is needed/, answer);
      assert.equal(status, 2, out);
    }
  }
});
