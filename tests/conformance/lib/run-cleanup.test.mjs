import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";
import { dockerInFront, leftovers, removeAll, start } from "./fixture.mjs";
import { assertGone, harnessWith } from "./run-fixture.mjs";

for (const [what, build, expected, status] of [
  ["a signal", "sleep 300", /^Stopping/m, 130],
  ["another failure", "echo broken >&2; exit 7", /bash: exit status 7: [^]*broken/, 1],
  ["a run without a failure", "true", /node 13 .*pass/, 1],
]) {
  test(`a clean-up that fails after ${what} is told, and hides nothing`, async (t) => {
    const harness = await harnessWith(t, "node", build);
    const PATH = dockerInFront(
      harness.dir, `if [ "$1" = rm ]; then echo "no way to remove it" >&2; exit 1; fi\nexec "$REAL" "$@"`,
    );
    const run = start(harness, { PATH });
    await run.until("isolation: checked");
    const project = run.project();
    t.after(() => removeAll(project));
    if (what === "a signal") {
      run.child.kill("SIGINT");
    }
    const result = await run.ended;
    assert.match(result.out, new RegExp(`CLEAN-UP FAILED  ${project} left behind: container \\w+`));
    assert.match(result.out, /no way to remove it/);
    assert.match(result.out, expected);
    assert.equal(result.status, status);
    // What it tells the person to do does remove everything.
    const commands = result.out.split("Remove it with:\n\n")[1].match(/^  docker .*$/gm).join("\n");
    assert.notDeepEqual(leftovers(project, harness.temporary), []);
    execFileSync("sh", ["-ec", commands], { stdio: "pipe" });
    assertGone(run, harness);
  });
}
