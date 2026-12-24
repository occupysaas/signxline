// No scenario runs yet (Tasks 7 to 12), so every report here is made up.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { folder } from "./fixture.mjs";
import { LANGUAGES, parsePins } from "./pins.mjs";
import {
  check, checkLogs, intoMatrix, kindOf, redact, required, toMatrix, verdicts, writeLog, writeReport,
} from "./results.mjs";

const script = fileURLToPath(new URL("results.mjs", import.meta.url));
const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const matrixText = read("../../../docs/compat/matrix.md");

// The pins of this repository, with tests for the suites as Tasks 7 to 10 will
// name them.
const pins = parsePins(read("../pins.toml"));
for (const language of LANGUAGES) {
  pins.sources[language].tests = { 1: ["first", "view"], 2: ["mail"], 10: ["values"] };
}

function cell(scenario, language) {
  const runs = required(scenario).map(({ part, level }) => ({
    part,
    level,
    result: "pass",
    seconds: 3,
    tests: part === "suite" ? [...pins.sources[language].tests[scenario]] : [],
    log: `logs/${scenario}-${language}-${part}-${level}.txt`,
  }));
  return { scenario, language, result: "pass", reason: "", runs };
}

const SCENARIOS = Array.from({ length: 13 }, (_, i) => i + 1);

function report(languages = LANGUAGES, more = {}) {
  return {
    pins: structuredClone(pins),
    sources: languages.map((language) => {
      const { commit, added } = pins.sources[language];
      return { language, commit, added: [...added] };
    }),
    image: `sha256:${"a".repeat(64)}`,
    mode: "dev",
    kind: languages.length === 4 ? "full" : "partial",
    cells: languages.flatMap((language) => SCENARIOS.map((scenario) => cell(scenario, language))),
    ...more,
  };
}

const find = (of, scenario, language) => of.cells.find((c) => c.scenario === scenario && c.language === language);
const verdict = (of, scenario, language = "node") => find({ cells: verdicts(of, pins) }, scenario, language);

test("each cell needs the runs of the spec's section 4", () => {
  const text = (scenario) => required(scenario).map(({ part, level }) => `${part} ${level}`);
  for (const scenario of [1, 2, 10]) {
    assert.deepEqual(text(scenario), ["suite null", "driver B-T", "driver B-B"]);
  }
  assert.deepEqual(text(11), ["driver B-T", "driver B-B"]);
  for (const scenario of [3, 4, 5, 6, 7, 8, 9, 12, 13]) {
    assert.deepEqual(text(scenario), ["driver null"]);
  }
  assert.throws(() => required(14));
});

test("a full run in which everything passed is 52 passes", () => {
  const all = verdicts(report(), pins);
  assert.equal(all.length, 52);
  assert.deepEqual(all.filter((c) => c.result !== "pass"), []);
});

test("a cell passes only if every required run is there once and passed", () => {
  const changes = {
    "without its suite": (c) => c.runs.shift(),
    "with B-T alone": (c) => c.runs.pop(),
    "B-B twice, no B-T": (c) => (c.runs[1].level = "B-B"),
    "a run twice": (c) => c.runs.push(structuredClone(c.runs[2])),
    "a run too many": (c) => c.runs.push({ ...c.runs[2], level: null }),
    "a run that failed": (c) => (c.runs[2].result = "fail"),
    "a run that was skipped": (c) => (c.runs[2].result = "skipped"),
    "a run without a result": (c) => delete c.runs[1].result,
    "a run without a log": (c) => delete c.runs[1].log,
    "a log outside the report": (c) => (c.runs[1].log = "logs/../../x.txt"),
    "a run without a time": (c) => delete c.runs[1].seconds,
  };
  for (const [what, change] of Object.entries(changes)) {
    const made = report();
    change(find(made, 1, "node"));
    assert.equal(verdict(made, 1).result, "fail", what);
    assert.equal(verdict(made, 1, "java").result, "pass", what);
  }
  const twice = report();
  find(twice, 1, "node").runs.push(find(twice, 1, "node").runs[2]);
  assert.equal(verdict(twice, 1).reason, "driver B-B is there twice");
  const cellTwice = report();
  cellTwice.cells.push(find(cellTwice, 3, "node"));
  assert.deepEqual(verdict(cellTwice, 3), { scenario: 3, language: "node", result: "fail", reason: "it is in the report twice" });
});

test("a stored result is not believed, and can only take a pass away", () => {
  const made = report();
  find(made, 3, "node").runs[0].result = "fail";
  assert.equal(verdict(made, 3).result, "fail");
  find(made, 11, "node").result = "fail";
  assert.equal(verdict(made, 11).result, "fail");
  find(made, 13, "node").result = "not_run";
  assert.equal(verdict(made, 13).result, "not_run");
  find(made, 5, "node").runs = [];
  assert.equal(verdict(made, 5).result, "not_run");
  find(made, 6, "node").runs[0].result = "not_run";
  assert.equal(verdict(made, 6).result, "not_run");
  // Some of the runs that a cell needs are no pass, and no "not run" either.
  find(made, 2, "node").runs.length = 1;
  assert.equal(verdict(made, 2).result, "fail");
});

test("a suite result without exactly the pinned tests is a failure", () => {
  for (const tests of [
    [], ["first"], ["first", "view", "more"], ["first", "first"], ["first", "view", "view"], ["First", "view"],
    ["first", { name: "view", result: "skipped" }], undefined, "first view",
  ]) {
    const made = report();
    find(made, 1, "node").runs[0].tests = tests;
    assert.equal(verdict(made, 1).result, "fail", JSON.stringify(tests));
    assert.match(verdict(made, 1).reason, /pinned tests/);
  }
  const reordered = report();
  find(reordered, 1, "node").runs[0].tests.reverse();
  assert.equal(verdict(reordered, 1).result, "pass");
  // Without names in the pins nothing can pass, whatever ran.
  const unpinned = parsePins(read("../pins.toml"));
  const empty = report();
  find(empty, 2, "node").runs[0].tests = [];
  for (const made of [report(), empty]) {
    assert.equal(verdicts(made, unpinned).find((c) => c.scenario === 2 && c.language === "node").result, "fail");
  }
});

test("a cell whose source scenario didn't pass is not run", () => {
  for (const [source, users] of [[1, [4, 5]], [2, [6, 7, 8]], [10, [9, 12]]]) {
    for (const change of [(c) => (c.runs[0].result = "fail"), (c) => (c.runs = [])]) {
      const made = report();
      change(find(made, source, "node"));
      for (const scenario of users) {
        const { result, reason } = verdict(made, scenario);
        assert.deepEqual([result, reason], ["not_run", `scenario ${source} didn't pass`]);
        assert.equal(verdict(made, scenario, "python").result, "pass");
      }
      assert.equal(verdict(made, 3).result, "pass");
    }
  }
  const alone = report(["node"]);
  alone.cells = [find(alone, 5, "node")];
  assert.equal(verdicts(alone, pins)[0].result, "not_run");
  // Stand-ins take the place of the source scenarios. Such a report goes nowhere.
  alone.kind = "stand_in";
  assert.equal(verdicts(alone, pins)[0].result, "pass");
});

test("the examples of a language must be the pinned ones", () => {
  const changes = [
    (s) => (s.commit = "0".repeat(40)),
    (s) => s.added.push("Example.js"),
    (s) => (s.language = "other"),
  ];
  for (const change of changes) {
    const made = report();
    change(made.sources[0]);
    assert.equal(verdict(made, 3).result, "fail");
    assert.equal(verdict(made, 3, "java").result, "pass");
  }
  const twice = report();
  twice.sources.push({ ...twice.sources[0], commit: "0".repeat(40) });
  assert.equal(verdict(twice, 3).result, "fail");
});

test("the matrix has the verdicts, and the same report gives the same bytes", () => {
  const made = report();
  find(made, 2, "java").runs.pop();
  find(made, 9, "csharp").runs = [];
  find(made, 9, "csharp").reason = `failed in /home/somebody at ${new Date().toISOString()}`;
  const table = toMatrix(made, pins);
  assert.match(table, /^\| 1 \| Embedded signing \| pass \| pass \| pass \| pass \|$/m);
  assert.match(table, /^\| 2 \| Signing via email \| pass \| pass \| fail \| pass \|$/m);
  assert.match(table, /^\| 6 \| Envelope recipients \| pass \| pass \| not run \| pass \|$/m);
  assert.match(table, /^\| 9 \| Envelope tab data \| pass \| pass \| pass \| not run \|$/m);
  assert.match(table, /^- 2, Java: fail: driver B-B is missing$/m);
  assert.match(table, /^- 6, Java: not run: scenario 2 didn't pass$/m);
  assert.doesNotMatch(table, /somebody|\/home|\d\d:\d\d/);
  assert.ok(table.includes(pins.sources.node.commit) && table.includes(made.image));

  const shuffled = structuredClone(made);
  shuffled.cells.reverse();
  shuffled.sources.reverse();
  shuffled.cells.forEach((c) => c.runs.reverse().forEach((run) => (run.seconds += 5)));
  assert.equal(toMatrix(shuffled, pins), table);
  // Podman gives an image's ID without the name of the hash.
  assert.equal(toMatrix({ ...made, image: "a".repeat(64) }, pins), table);
});

test("only a full run of the pins reaches the matrix", () => {
  const refused = {
    partial: { kind: "partial" },
    weekly: { kind: "weekly" },
    "stand-in": { kind: "stand_in" },
    "no kind": { kind: undefined },
    "production mode": { mode: "prod" },
    "no image": { image: "signxline:latest" },
  };
  for (const [what, more] of Object.entries(refused)) {
    assert.throws(() => toMatrix(report(LANGUAGES, more), pins), /not a full run/, what);
  }
  assert.throws(() => toMatrix(report(["node"], { kind: "full" }), pins), /not a full run/);
  const changes = {
    "a cell less": (r) => r.cells.pop(),
    "a cell twice": (r) => r.cells.push(r.cells[0]),
    "a cell for another": (r) => (r.cells[0] = r.cells[1]),
    "a cell too many": (r) => r.cells.push({ ...r.cells[0], scenario: 14 }),
    "older pins": (r) => (r.pins.sources.java.sdk = "docusign-esign-java 6.3.0"),
    "other tests in its pins": (r) => (r.pins.sources.node.tests[2] = []),
    "a source less": (r) => r.sources.pop(),
    "another commit": (r) => (r.sources[1].commit = "0".repeat(40)),
  };
  for (const [what, change] of Object.entries(changes)) {
    const made = report();
    change(made);
    assert.throws(() => toMatrix(made, pins), /not a full run/, what);
  }
});

test("a result from a named image, or of a part, isn't a full run", () => {
  const all = { languages: LANGUAGES };
  assert.equal(kindOf(all), "full");
  assert.equal(kindOf({ ...all, named: true }), "partial");
  assert.equal(kindOf({ ...all, scenario: 3 }), "partial");
  assert.equal(kindOf({ languages: ["node"] }), "partial");
  assert.equal(kindOf({ ...all, standIn: true, named: true }), "stand_in");
  assert.equal(kindOf({ ...all, weekly: true }), "weekly");
});

test("a release needs exactly the 52 cells, all passed", () => {
  const matrix = intoMatrix(matrixText, toMatrix(report(), pins));
  const release = (made, more = {}) => check(made, { release: true, matrix, pins, ...more });
  assert.deepEqual(release(report()), { problems: [], compared: 52 });
  const changes = {
    "a cell less": (r) => r.cells.pop(),
    "a cell twice": (r) => r.cells.push(r.cells[0]),
    "a cell too many": (r) => r.cells.push({ ...r.cells[0], scenario: 14 }),
    "a cell not run": (r) => (find(r, 3, "node").runs = []),
    "a cell failed": (r) => (find(r, 3, "node").runs[0].result = "fail"),
    partial: (r) => (r.kind = "partial"),
    "a stand-in": (r) => (r.kind = "stand_in"),
  };
  for (const [what, change] of Object.entries(changes)) {
    const made = report();
    change(made);
    assert.notDeepEqual(release(made).problems, [], what);
  }
  // A table that says "fail" too doesn't make a release of it.
  const failed = report();
  find(failed, 3, "node").runs[0].result = "fail";
  const agreeing = intoMatrix(matrixText, toMatrix(failed, pins));
  assert.deepEqual(release(failed, { matrix: agreeing }).problems, ["3, node: fail: driver didn't pass"]);
  // The table must hold the results too.
  assert.notDeepEqual(release(report(), { matrix: matrixText }).problems, []);
});

test("a Node-only report finds a wrong Node cell, and ignores the other languages", () => {
  const full = report();
  find(full, 3, "python").runs = [];
  const matrix = intoMatrix(matrixText, toMatrix(full, pins));
  const node = (made) => check(made, { languages: ["node"], matrix, pins });
  assert.deepEqual(node(report(["node"])), { problems: [], compared: 13 });

  const failed = report(["node"]);
  find(failed, 3, "node").runs = [];
  assert.deepEqual(node(failed).problems, ["3, node: the matrix says pass, this run says not run"]);
  // The other way round, too: the table is then out of date.
  const wrong = matrix.replace(/^(\| 3 \| [^|]+\|) pass \|/m, "$1 fail |");
  assert.deepEqual(check(report(["node"]), { languages: ["node"], matrix: wrong, pins }).problems, [
    "3, node: the matrix says fail, this run says pass",
  ]);
  assert.deepEqual(check(report(["java"]), { languages: ["java"], matrix: wrong, pins }).problems, []);

  const short = report(["node"]);
  short.cells.pop();
  assert.match(node(short).problems.join(), /13, node: not in the report/);
  assert.notDeepEqual(node(report(["java"])).problems, []);
  assert.notDeepEqual(node(report(["node"], { kind: "stand_in" })).problems, []);
  assert.notDeepEqual(node(report(["node"], { kind: "weekly" })).problems, []);
  assert.notDeepEqual(node(report(["node"], { mode: "prod" })).problems, []);
  assert.throws(() => check(report(["node"]), { matrix, pins }), /release or languages/);
  assert.throws(() => check(report(["node"]), { languages: ["ruby"], matrix, pins }), /no such language/);
});

test("the matrix of this repository holds no result yet", () => {
  assert.match(matrixText, /<!-- conformance:begin -->\nNo full run has been made yet[^|]*<!-- conformance:end -->/);
  assert.deepEqual(check(report(["node"]), { languages: ["node"], matrix: matrixText, pins }), {
    problems: [],
    compared: 0,
  });
});

test("a matrix without its one block, or with a broken one, is a problem", () => {
  const table = toMatrix(report(), pins);
  const full = intoMatrix(matrixText, table);
  assert.equal(intoMatrix(full, table), full);
  for (const text of ["# Matrix\n", `${full}\n${full}`]) {
    assert.throws(() => intoMatrix(text, table), /marked block/);
    assert.throws(() => check(report(["node"]), { languages: ["node"], matrix: text, pins }), /marked block/);
  }
  for (const broken of [full.replace(/^\| 3 \|.*\n/m, ""), full.replace("| pass |", "| yes |")]) {
    assert.throws(() => check(report(["node"]), { languages: ["node"], matrix: broken, pins }), /can't be read/);
  }
});

const b64 = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
const jwt = `${b64({ alg: "RS256", typ: "JWT" })}.${b64({ sub: "user", aud: "account-d" })}.${"Sg9_-x".repeat(20)}`;
const opaque = "q7Vd-Tz0_kPmW2nXbY4cHsJfR9uLaE1oGiN5tQ3xZ8w";
const wrapped = (value, size = 24) => value.match(new RegExp(`.{1,${size}}`, "g")).join("\n    ");
const percent = (value) => encodeURIComponent(value).replaceAll(".", "%2E");

test("links, tokens and codes are removed", () => {
  const texts = {
    "signing link": `Open https://sign.example.test/s/${opaque} to sign`,
    "embedded view": `{"url":"https://sign.example.test/signing/view/${opaque}"}`,
    "download link": `GET https://sign.example.test/signing/d/${opaque}`,
    "escaped link": `{"url":"https:\\/\\/sign.example.test\\/s\\/${opaque}"}`,
    "encoded link": `returnUrl=${percent(`https://sign.example.test/signing/view/${opaque}`)}&x=1`,
    "twice encoded": `u=https%253A%252F%252Fsign.example.test%252Fs%252F${opaque}`,
    "split link": `https://sign.example.test/signing/d/${wrapped(opaque)}\nnext line`,
    bearer: `Authorization: Bearer ${opaque}`,
    "bearer, encoded": `authorization=Bearer%20${opaque}`,
    "bearer, plus": `header=Bearer+${opaque}`,
    "bearer, on the next line": `Authorization: Bearer\n    ${opaque}`,
    "bearer, split": `Authorization: Bearer ${wrapped(opaque)}`,
    "basic": `Authorization: Basic ${Buffer.from(`key:${opaque}`).toString("base64")}`,
    jwt: `token ${jwt} expired`,
    "jwt, encoded": `grant_type=jwt&assertion=${percent(jwt)}`,
    "jwt, split": `The assertion is ${wrapped(jwt, 64)}\n`,
    "jwt, split with \\n in JSON": `{"error":"bad ${jwt.match(/.{1,40}/g).join("\\n")}"}`,
    "access token": `{"access_token":"${opaque}","token_type":"Bearer"}`,
    "access token, split": `{"access_token": "${wrapped(opaque)}"}`,
    "refresh token": `refresh_token=${opaque}&client_id=1`,
    "a token by name": `{"token":"${opaque}"}`,
    "split, then more text": `GET /signing/view/${wrapped(opaque, 20)} was refused`,
    "bearer, split, then more text": `Authorization: Bearer ${wrapped(opaque, 20)} expired`,
    "jwt, split, then more text": `token ${wrapped(jwt, 64)} expired`,
    "link, split after the slash": `https://sign.example.test/s/\n${opaque}`,
    // What the signing app sends.
    "access code, signing app": `POST /signing/api/sessions/1/access-code {"code":"4711abc"}`,
    "access code, signing app, spaces": `{"code": "my 4711abc"}`,
    "access code": `{"accessCode":"4711abc"}`,
    "access code with spaces": `{"accessCode": "open 4711abc now"}`,
    "access code, escaped": `body: "{\\"accessCode\\":\\"4711abc\\"}"`,
    "access code, encoded": `q=${percent('{"accessCode":"4711abc"}')}`,
    "access code, query": `POST /x?access_code=4711abc&y=2`,
    "access code, Python": `{'access_code': '4711abc', 'name': 'x'}`,
    "access code, C#": `AccessCode = 4711abc, Name = x`,
    "access code, prose": `The access code: 4711abc`,
    "authorization code": `Location: http://localhost:5000/callback?code=${opaque}&state=1`,
    "authorization code, short": `GET /cb?state=1&code=4711abc`,
    "authorization code, form": `grant_type=authorization_code&code=${opaque}`,
    "authorization code, on its own": `body: code=${opaque}`,
    "authorization code, JSON": `{"code":"${opaque}"}`,
    "authorization code, encoded": `u=%2Fcb%3Fcode%3D${opaque}%26state%3D1`,
    "verifier": `code_verifier=${opaque}`,
    "secret": `client_secret=4711abc`,
    cookie: `Set-Cookie: signing_session=4711abc; HttpOnly`,
  };
  for (const [what, text] of Object.entries(texts)) {
    const result = redact(text);
    assert.match(result, /\[removed\]/, what);
    // No piece of a secret, also not of one that was split.
    for (const secret of [opaque, jwt, Buffer.from(`key:${opaque}`).toString("base64"), "4711abc"]) {
      for (let at = 0; at + 7 <= secret.length; at++) {
        assert.ok(!result.includes(secret.slice(at, at + 7)), `${what}: ${result}`);
      }
    }
    assert.equal(redact(result), result, what);
  }
  assert.equal(redact(`a /s/${opaque} b`), "a /s/[removed] b");
  assert.match(redact(`https://x.test/signing/d/${wrapped(opaque)}\nnext line`), /\nnext line$/);
});

test("ordinary text stays as it is", () => {
  for (const text of [
    "",
    "✔ sendEnvelopeForEmbeddedSigning method should create an envelope and a recipients view (3 s)",
    "test_sign_via_email PASSED\ntest_embedded_signing_worker PASSED\n",
    "Bearer token is missing. Bearer authentication is required.",
    '{"token_type":"Bearer","expires_in":3600}',
    '{"errorCode":"ENVELOPE_DOES_NOT_EXIST","message":"The access code is wrong."}',
    "{ code: 'ECONNREFUSED' }",
    '{"code":"ERR_MODULE_NOT_FOUND"}',
    '{"code":"ECONNREFUSED","statusCode":"401"}',
    '{"code":401}',
    "exit code=1\nstatus code: 401",
    `commit ${"079c5eb22f931932bc4480d14843071d3a3f2d01"} image sha256:${"b".repeat(64)}`,
    "envelopeId: 6f9619ff-8b86-d011-b42d-00c04fc964ff",
    "/restapi/v2.1/accounts/6f9619ff/envelopes/1/documents/combined",
    "GET /s/{token} 200\nGET /signing/api/sessions 200",
    "Authorization: Bearer [removed]\n200 OK",
    `GET /signing/view/[removed]\nversion2 of the page`.replace("[removed]", "{token}"),
    "files in /s/\nnext line",
    "Authorization: Bearer [removed]\n2026-12-24T10:00:00Z INFO done",
    "at PrivateKeyJwtKeyJsonHandlerFactory (node:internal/modules:1)",
    "grant_type=authorization_code&redirect_uri=x",
  ]) {
    assert.equal(redact(text), text, text);
  }
});

test("logs and reports are redacted before they are written", (t) => {
  const dir = folder(t);
  writeLog(dir, "logs/1-node-driver-B-T.txt", Buffer.from(`Authorization: Bearer ${opaque}\ndone\n`));
  assert.equal(readFileSync(join(dir, "logs/1-node-driver-B-T.txt"), "utf8"), "Authorization: Bearer [removed]\ndone\n");
  assert.throws(() => writeLog(dir, "../x.txt", "x"));
  assert.throws(() => writeLog(dir, "/tmp/x.txt", "x"));

  const made = report(["node"]);
  find(made, 3, "node").reason = `error: no https://sign.example.test/s/${opaque} for "${jwt}"`;
  writeReport(dir, made);
  const written = readFileSync(join(dir, "report.json"), "utf8");
  assert.ok(!written.includes(opaque) && !written.includes(jwt.slice(-30)));
  const back = JSON.parse(written);
  assert.deepEqual([back.image, back.sources, back.pins], [made.image, made.sources, made.pins]);
});

test("each run has a log beside the report, and it is redacted", (t) => {
  const dir = folder(t);
  const made = report(["node"]);
  const logs = made.cells.flatMap((c) => c.runs.map((run) => run.log));
  logs.forEach((log) => writeLog(dir, log, "done\n"));
  assert.deepEqual(checkLogs(made, dir), []);
  writeFileSync(join(dir, logs[0]), `Bearer ${opaque}\n`);
  assert.match(checkLogs(made, dir).join(), /is not redacted/);
  writeLog(dir, logs[0], "done\n");
  delete made.cells[0].runs[0].log;
  made.cells[1].runs[0].log = "logs/none.txt";
  assert.equal(checkLogs(made, dir).length, 2);
});

test("make conformance-matrix writes the table from a full run only", (t) => {
  const dir = folder(t);
  const target = join(dir, "matrix.md");
  writeFileSync(target, matrixText);
  // With the pins of this repository, which name no tests yet, the suites fail.
  const made = report(LANGUAGES, { pins: parsePins(read("../pins.toml")) });
  const write = (of) => {
    writeReport(dir, of);
    return execFileSync(process.execPath, [script, "matrix", join(dir, "report.json"), target], {
      encoding: "utf8",
      stdio: "pipe",
    });
  };
  assert.throws(() => write(made), /has no log|no such log|ENOENT/);
  mkdirSync(join(dir, "logs"));
  made.cells.flatMap((c) => c.runs).forEach((run) => writeLog(dir, run.log, "done\n"));
  assert.throws(() => write({ ...made, kind: "partial" }), /not a full run/);
  assert.equal(readFileSync(target, "utf8"), matrixText);
  write(made);
  assert.match(readFileSync(target, "utf8"), /^\| 3 \| Send binary documents \| pass \| pass \| pass \| pass \|$/m);
  assert.match(readFileSync(target, "utf8"), /^\| 1 \| Embedded signing \| fail \| fail \| fail \| fail \|$/m);
});
