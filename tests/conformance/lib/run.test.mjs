// Runs the whole harness, with an example of the tests' own in the place of a language.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import {
  docker, dockerInFront, folder, harnessWith as fixture, leftovers, removeAll, runnerImage, signxlineImage, start,
} from "./fixture.mjs";
import { checkLogs, toMatrix, verdicts } from "./results.mjs";

// What a language's program does first: it gets a token with the JWT grant, is
// told the address of the REST API, and uses it as it is, without a port.
const CLIENT = `
cat > /build/client.mjs <<'JS'
import { sign } from "node:crypto";
import { readFileSync } from "node:fs";
const app = JSON.parse(readFileSync("/trust/app.json"));
const b64 = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
const now = Math.floor(Date.now() / 1000);
const claims = { iss: app.integrationKey, sub: app.user, aud: "account-d.docusign.com", iat: now, exp: now + 600,
  scope: "signature impersonation" };
const text = b64({ alg: "RS256", typ: "JWT" }) + "." + b64(claims);
const assertion = text + "." + sign("sha256", Buffer.from(text), readFileSync("/trust/app.key")).toString("base64url");
const json = async (url, options) => {
  const answer = await fetch(url, options);
  if (!answer.ok) throw new Error(url + ": " + answer.status + " " + (await answer.text()));
  return answer.json();
};
const { access_token } = await json("https://account-d.docusign.com/oauth/token", { method: "POST",
  body: new URLSearchParams({ grant_type: "urn:ietf:params:oauth:grant-type:jwt-bearer", assertion }) });
const headers = { authorization: "Bearer " + access_token };
const { accounts } = await json("https://account-d.docusign.com/oauth/userinfo", { headers });
if (accounts[0].base_uri !== "https://demo.docusign.net") throw new Error(accounts[0].base_uri);
if (accounts[0].account_id !== app.account) throw new Error("another run's account");
await json(accounts[0].base_uri + "/restapi/v2.1/accounts/" + app.account + "/envelopes?from_date=2026-01-01", { headers });
JS
NODE_EXTRA_CA_CERTS=/trust/ca.crt node /build/client.mjs`;

const assertGone = (run, { temporary }) => assert.deepEqual(leftovers(run.project(), temporary), []);

test("a run reaches signxline on 443, passes and leaves nothing", async (t) => {
  const harness = await harnessWith(t, "node", `
    test "$(cat /source/Example)" = unchanged
    if echo x > /source/Example || echo x > /source/new; then echo "the source can be written"; exit 1; fi 2>/dev/null
    test ! -e /source/.git
    ${CLIENT}`);
  const run = start(harness);
  const { status, out } = await run.ended;
  assert.match(out, /^node: the source is commit [0-9a-f]{40}, unchanged$/m);
  assert.match(out, /^isolation: checked for client, gotenberg, node, server, signer\nnode: built$/m);
  assert.match(out, /node 13 .*pass/);
  assert.equal(status, 0, out);
  assertGone(run, harness);
});

test("the settings of an example are beside its source before it runs, and in the report", async (t) => {
  const harness = await harnessWith(t, "python", `
    cmp /source/app/private.key /trust/app.key
    test "$(cat /source/app/ds_config.py)" = "the sample"
    if echo x > /source/app/ds_config.py; then echo "the source can be written"; exit 1; fi 2>/dev/null`,
  { "app/ds_config_sample.py": "the sample\n" });
  const { status, out } = await start(harness).ended;
  assert.match(out, /^python: the source is commit [0-9a-f]{40}, unchanged$/m);
  assert.match(out, /^python: built$/m);
  assert.equal(status, 0, out);
  const report = JSON.parse(readFileSync(join(harness.cache, "report/report.json"), "utf8"));
  assert.deepEqual(report.sources[0].added, ["app/private.key", "app/ds_config.py"]);
  // Only the run's own copy gets them.
  assert.deepEqual(readdirSync(join(harness.source, "app")), ["ds_config_sample.py"]);
});

test("a file that comes with the settings, and isn't one of them, stops the run", async (t) => {
  const harness = await harnessWith(t, "python", "true", { "app/ds_config_sample.py": "the sample\n" });
  const file = join(harness.copy, "lib/added.mjs");
  const text = readFileSync(file, "utf8");
  const more = text.replace("  for (const file of added) {", '  await writeFile(join(source, "app/more.py"), "");\n$&');
  assert.notEqual(more, text);
  writeFileSync(file, more);
  const run = start(harness);
  const { status, out } = await run.ended;
  assert.match(out, /FAILED  python: .* is not commit .*:\n  app\/more\.py\n/, out);
  assert.doesNotMatch(out, /isolation: checked|python: built/);
  assert.equal(status, 1);
  assertGone(run, harness);
});

// An example's driver that asks signxline itself. It also says what it knows:
// its token, a link, and the key, whole and line by line. `answer` is what it
// tells of the envelope.
const driver = (answer) => `
cat > /build/driver.mjs <<'JS'
import { readFileSync } from "node:fs";
const { token, basePath, account, envelopeId, folderName } = JSON.parse(process.argv[3]);
const key = readFileSync("/trust/app.key", "utf8");
console.log("token <" + token + ">, key <" + key + ">");
// No pattern knows it like this.
console.log("base64 <" + Buffer.from(token).toString("base64") + ">");
key.trim().split("\\n").slice(1, -2).forEach((line) => console.log("line <" + line + ">"));
console.error("opaque <" + "q7Vd-Tz0_kPmW2n" + "> at the end");
const folder = folderName ? "sentitems" : "recyclebin";
const answer = await fetch(basePath + "/v2.1/accounts/" + account + "/folders/" + folder, {
  method: "PUT", headers: { authorization: "Bearer " + token, "content-type": "application/json" },
  body: JSON.stringify({ envelopeIds: [envelopeId] })
});
const data = await answer.json();
console.log(JSON.stringify({ url: "https://x.example.test/view/q7Vd-Tz0_kPmW2n", data: ${answer} }));
JS
printf '#!/bin/sh\\nNODE_EXTRA_CA_CERTS=/trust/ca.crt exec node /build/driver.mjs "$@"\\n' > /usr/local/bin/driver
chmod 0755 /usr/local/bin/driver`;

// Exercise the real folder API even in tests of setup and cleanup.
function harnessWith(t, language, build, files) {
  return fixture(t, language, driver("data") + "\n" + build, files);
}

test("the driver report keeps no secrets and cannot populate the matrix", async (t) => {
  const harness = await harnessWith(t, "node", "true");
  const run = start(harness, {}, "run", "13");
  const { status, out } = await run.ended;
  assert.match(out, /^node 13 .*: pass$/m, out);
  assert.equal(status, 0, out);
  assertGone(run, harness);

  const folder = join(harness.cache, "report");
  const report = JSON.parse(readFileSync(join(folder, "report.json"), "utf8"));
  assert.deepEqual([report.kind, report.mode, report.sources[0].added], ["partial", "dev", []]);
  assert.equal(report.cells.length, 1);
  assert.equal(report.cells[0].result, "pass");
  assert.throws(() => toMatrix(report, report.pins), /its kind is partial/);
  assert.deepEqual(checkLogs(report, folder), []);
  const log = readFileSync(join(folder, report.cells[0].runs[0].log), "utf8");
  assert.match(log, /^token <\[removed\]>, key <\[removed\]\n?>$/m, log);
  assert.match(log, /^base64 <\[removed\]=*>$/m);
  assert.ok(log.match(/^line <\[removed\]>$/gm).length > 10, log);
  assert.doesNotMatch(log, /^line <(?!\[removed\]>)/m);
  assert.match(log, /^opaque <\[removed\]> at the end$/m);
  assert.doesNotMatch(log, /q7Vd/);
  assert.match(log, /^Every check passed\.$/m);
});

test("a wrong answer of an example fails the run, and the other cells are still told", async (t) => {
  const wrong = '{ envelopes: [{ envelopeId: "11111111-8b86-4011-b42d-00c04fc964ff" }] }';
  const harness = await fixture(t, "node", driver(wrong));
  const { status, out } = await start(harness, {}, "run", null).ended;
  assert.match(out, /^node 13 .*FAILED: deleted, .*11111111-8b86-4011/m, out);
  assert.match(out, /^node 5 .*not run: scenario 1 didn't pass/m);
  assert.equal(status, 1);
  const report = JSON.parse(readFileSync(join(harness.cache, "report/report.json"), "utf8"));
  assert.deepEqual(report.cells.map(({ scenario }) => scenario), Array.from({ length: 13 }, (_, i) => i + 1));
  assert.deepEqual(verdicts(report, report.pins).filter(({ result }) => result === "pass"), []);
  assert.deepEqual(readdirSync(join(harness.cache, "report/logs")).length, 13);
});

test("a mistake of the harness in a scenario ends the run, and is no failure of the example", async (t) => {
  const harness = await harnessWith(t, "node", "true");
  const [marker, crasher] = [join(harness.dir, "marker"), join(harness.dir, "crash.mjs")];
  // Breaks the handler of the driver's end, and nothing after it.
  writeFileSync(crasher, `import { existsSync } from "node:fs";
    const { concat } = Buffer;
    Buffer.concat = (...args) => {
      if (Buffer.concat.broken || !existsSync(${JSON.stringify(marker)})) return concat(...args);
      Buffer.concat.broken = true;
      throw new Error("can't be joined");
    };`);
  const PATH = dockerInFront(harness.dir, `case "$*" in *"-node-1 driver 13 "*) sleep 1; touch '${marker}' ;; esac\nexec "$REAL" "$@"`);
  const run = start(harness, { PATH, NODE_OPTIONS: `--import=${crasher}` }, "run", null);
  const { status, out } = await run.ended;
  assert.match(out, /^FAILED  a mistake in the harness: Error: can't be joined$/m, out);
  assert.doesNotMatch(out, /^node \d+ \(/m);
  assert.ok(!existsSync(join(harness.cache, "report")));
  assert.equal(status, 1);
  assertGone(run, harness);
});

test("no key of the run is in an error that quotes it", async (t) => {
  const harness = await harnessWith(t, "node", "true");
  const PATH = dockerInFront(harness.dir, `if [ "$1" != compose ]; then exec "$REAL" "$@"; fi
    for file in server/master_key server/tls.key trust/app.key; do
      sed "s/^/$(basename $file) </; s/$/>/" "$RUN_DIR/$file"
    done >&2
    exit 1`);
  const run = start(harness, { PATH });
  const { status, out } = await run.ended;
  assert.equal(status, 1, out);
  const lines = out.match(/^.*(master_key|tls\.key|app\.key) <.*$/gm);
  assert.match(out, /master_key <\[removed\]>/);
  const shown = lines.filter((line) => !/<(\[removed\]|-----(BEGIN|END) [A-Z ]*KEY-----|.{1,5})>$/.test(line));
  assert.deepEqual(shown, []);
  assert.ok(lines.filter((line) => line.includes("[removed]")).length > 20, out);
  assertGone(run, harness);
});

test("a build that fails fails the run", async (t) => {
  const harness = await harnessWith(t, "node", "echo broken >&2; exit 7");
  const run = start(harness);
  const { status, out } = await run.ended;
  assert.match(out, /bash: exit status 7: [^]*broken/);
  assert.equal(status, 1, out);
  assertGone(run, harness);
});

for (const language of ["java", "csharp"]) {
  test(`a changed ${language} source stops the run before anything starts`, async (t) => {
    const harness = await harnessWith(t, language, "true");
    const log = join(harness.dir, "docker.log");
    const env = { PATH: dockerInFront(harness.dir, `echo "$*" >> '${log}'\nexec "$REAL" "$@"`) };
    const calls = () => readFileSync(log, "utf8");

    writeFileSync(join(harness.source, "Example"), "changed\n");
    const changed = await start(harness, env).ended;
    assert.match(changed.out, new RegExp(`FAILED  ${language}: .* is not commit .*:\n  Example\n`));
    assert.equal(changed.status, 1, changed.out);
    assert.doesNotMatch(calls(), /^(run|compose|exec|create|start) /m);
    assert.deepEqual(readdirSync(harness.temporary), []);

    // The same run with the right source does compile it.
    writeFileSync(join(harness.source, "Example"), "unchanged\n");
    const right = await start(harness, env).ended;
    assert.equal(right.status, 0, right.out);
    assert.match(calls(), /^exec signxline-conformance-\S+ bash \/harness\/build.sh$/m);
  });
}

test("a setting of somebody's own in the source stops the run", async (t) => {
  const harness = await harnessWith(t, "node", "true");
  const pins = join(harness.copy, "pins.toml");
  writeFileSync(pins, readFileSync(pins, "utf8").replace("added = []", 'added = ["config.json"]'));
  writeFileSync(join(harness.source, "config.json"), "{}");
  const { status, out } = await start(harness).ended;
  assert.match(out, /FAILED  node: .*:\n  config.json\n/);
  assert.equal(status, 1);
});

// The runner of Node with another setting in compose.yaml, in place of its network.
const withNetwork = (harness, setting) => {
  const file = join(harness.copy, "compose.yaml");
  const text = readFileSync(file, "utf8");
  const changed = text
    .replace("  networks: [examples]\n\nservices:", `  ${setting}\n\nservices:`)
    .replace("\nnetworks:\n", "\nnetworks:\n  normal:\n");
  assert.ok(changed.includes(setting) && changed.includes("  normal:\n"));
  writeFileSync(file, changed);
};
for (const [what, setting] of [
  ["on a second, normal network", "networks: [examples, normal]"],
  ["on the host's network", "network_mode: host"],
  ["with a port on the host", 'networks: [examples]\n  ports: ["127.0.0.1::80"]'],
]) {
  test(`a runner ${what} stops the run before an example runs`, async (t) => {
    const harness = await harnessWith(t, "node", "true");
    withNetwork(harness, setting);
    const run = start(harness);
    const { status, out } = await run.ended;
    assert.match(out, new RegExp(`FAILED  These containers have a network or a port .*: ${run.project()}-node-1$`, "m"));
    assert.doesNotMatch(out, /node: built/);
    assert.equal(status, 1);
    assertGone(run, harness);
  });
}

test("a network joined while the examples run fails the run", async (t) => {
  const harness = await harnessWith(t, "node", "until test -e /build/go; do sleep 0.1; done");
  // An older report may not stay either.
  mkdirSync(join(harness.cache, "report"));
  const run = start(harness);
  await run.until("isolation: checked");
  const [normal, node] = [`${run.project()}-test-normal`, `${run.project()}-node-1`];
  docker("network", "create", normal);
  t.after(() => docker("network", "rm", normal));
  docker("network", "connect", normal, node);
  docker("exec", node, "touch", "/build/go");
  const { status, out } = await run.ended;
  assert.match(out, new RegExp(`node: built\nFAILED  These containers have a network or a port .*: ${node}$`, "m"));
  assert.doesNotMatch(out, /RESULT|not run/);
  assert.deepEqual(readdirSync(harness.cache).filter((name) => name.startsWith("report")), []);
  assert.equal(status, 1);
  assertGone(run, harness);
});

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
