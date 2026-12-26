import assert from "node:assert/strict";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { dockerInFront, folder, start } from "./fixture.mjs";
import { assertGone, harnessWith } from "./run-fixture.mjs";

// Throws in the harness itself as soon as it makes the run's keys. No container
// is needed: the `docker` in front only waits there, or ends if the exception is
// to come from the handler of its end.
for (const [what, crash, then] of [
  ["a rejection that nobody handles", "Promise.reject(error)", "exec sleep 60"],
  ["an exception that nobody catches", "setTimeout(() => { throw error; })", "exec sleep 60"],
  ["an exception in the handler of a program's end",
    "const { concat } = Buffer; Buffer.concat = () => { Buffer.concat = concat; throw error; }", "sleep 1; exit 0"],
]) {
  test(`${what} ends the run in order`, async (t) => {
    const harness = await harnessWith(t, "node", "true");
    const [marker, crasher] = [join(harness.dir, "marker"), join(harness.dir, "crash.mjs")];
    const link = "q7Vd-Tz0_kPmW2nXbY4cHsJfR9uLaE1oGiN5tQ3xZ8w";
    writeFileSync(crasher, `import { existsSync } from "node:fs";
      if (process.argv[1]?.endsWith("run.mjs")) {
        const timer = setInterval(() => {
          if (existsSync(${JSON.stringify(marker)})) {
            clearInterval(timer);
            const error = new Error("no answer from /s/${link}");
            ${crash};
          }
        }, 50);
        timer.unref();
      }`);
    const PATH = dockerInFront(harness.dir, `case "$*" in "run --rm"*) touch '${marker}'; ${then} ;; esac\nexec "$REAL" "$@"`);
    const run = start(harness, { PATH, NODE_OPTIONS: `--import=${crasher}` });
    const { status, out } = await run.ended;
    assert.equal(status, 1, out);
    assert.match(out, /no answer from \/s\/\[removed\]/);
    assert.ok(!out.includes(link), out);
    assertGone(run, harness);
  });
}

test("missing images: exit 2, with the command to run", async (t) => {
  const harness = await harnessWith(t, "node", "true");
  const attempt = async (env, message) => {
    // An older report must not be taken for one of this run.
    const report = join(env.CONFORMANCE_CACHE ?? harness.cache, "report");
    mkdirSync(report);
    const { status, out } = await start(harness, env).ended;
    assert.ok(!existsSync(report));
    assert.match(out, message);
    assert.equal(status, 2);
    assert.deepEqual(readdirSync(harness.temporary), []);
  };
  const command = "\n\n  make conformance-prepare LANG=node\n";
  await attempt({ CONFORMANCE_CACHE: folder(t) },
    new RegExp(`Missing: the image of signxline, the image for signing, the source for node, the image for node\\. .*${command}`));
  await attempt({ SIGNXLINE_IMAGE: "signxline-conformance-none" }, new RegExp(`Missing: the image of signxline\\. .*${command}`));
  // An image of another Dockerfile.
  const file = join(harness.copy, "node/Dockerfile");
  writeFileSync(file, `${readFileSync(file, "utf8")}ENV CHANGED=1\n`);
  await attempt({}, new RegExp(`Missing: the image for node\\. .*${command}`));
  // An engine that doesn't answer.
  const silent = /Docker, or Podman .* is needed: .*no end after 5 s/;
  // It gets minutes, for a slow machine. Only this copy waits less.
  const program = join(harness.copy, "run.mjs");
  let code = readFileSync(program, "utf8");
  for (const ask of ['docker(["ps", "-q"], { timeout: 300_000 })', 'run("docker", args, { check: false, timeout: 300_000 })']) {
    assert.equal(code.split(ask).length, 2, ask);
    code = code.replace(ask, ask.replace("300_000", "5000"));
  }
  writeFileSync(program, code);
  await attempt({ PATH: dockerInFront(folder(t), "exec sleep 600") }, silent);
  await attempt({ PATH: dockerInFront(folder(t), 'if [ "$1" = image ]; then exec sleep 600; fi\nexec "$REAL" "$@"') }, silent);
});
