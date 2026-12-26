import assert from "node:assert/strict";
import { readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { docker, dockerInFront, folder, runnerImage, signxlineImage, start } from "./fixture.mjs";
import { harnessWith } from "./run-fixture.mjs";

test("an image of another program than the checkout is refused, unless it is named", async (t) => {
  const harness = await harnessWith(t, "node", "true");
  const id = (name) => docker("image", "inspect", "-f", "{{.Id}}", name);
  const file = join(harness.root, "crates/one/lib.rs");
  // `docker build` only names an image that is there.
  const build = (more = "") => dockerInFront(folder(t), `if [ "$1" != build ]; then exec "$REAL" "$@"; fi
    ${more}
    case "$3" in *-server) id='${id(signxlineImage())}' ;; *) id='${id(runnerImage())}' ;; esac
    while [ "$1" != --iidfile ]; do shift; done
    echo "$id" > "$2"`);
  const run = (env) => start(harness, env).ended;

  writeFileSync(file, "changed");
  const old = await run();
  assert.match(old.out, /built from commit [0-9a-f]{40}, and this checkout .*:\n\n  make conformance-prepare LANG=node\n/);
  assert.equal(old.status, 2, old.out);
  assert.deepEqual(readdirSync(harness.temporary), []);

  const prepared = await start(harness, { PATH: build() }, "prepare").ended;
  assert.equal(prepared.status, 0, prepared.out);
  const fresh = await run();
  assert.equal(fresh.status, 0, fresh.out);
  assert.match(fresh.out, /signxline .*built from commit [0-9a-f]{40} with uncommitted changes/);

  writeFileSync(file, "changed again");
  assert.equal((await run()).status, 2);
  const named = await run({ SIGNXLINE_IMAGE: signxlineImage() });
  assert.equal(named.status, 0, named.out);
  assert.match(named.out, /signxline .*SIGNXLINE_IMAGE=\S+, which may be another program than this checkout/);
  const report = JSON.parse(readFileSync(join(harness.cache, "report/report.json"), "utf8"));
  assert.equal(report.namedImage, signxlineImage());

  const during = await start(harness, { PATH: build(`echo more >> '${file}'`) }, "prepare").ended;
  assert.match(during.out, /changed while the image was built/);
  assert.equal(during.status, 1);

  rmSync(join(harness.root, ".git"), { recursive: true });
  const unknown = await run();
  assert.match(unknown.out, /Can't tell which program this checkout holds/);
  assert.equal(unknown.status, 2);
});
