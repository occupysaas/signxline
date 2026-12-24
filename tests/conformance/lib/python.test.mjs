// What of Python's own part can be tested without signxline.

import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { folder, inRunner } from "./fixture.mjs";
import { parsePins } from "./pins.mjs";

const { tests } = parsePins(readFileSync(fileURLToPath(new URL("../pins.toml", import.meta.url)), "utf8")).sources.python;

// Runs a command after `code`, which Python loads by itself from this place.
function changed(t, code, command) {
  const dir = folder(t);
  writeFileSync(join(dir, "sitecustomize.py"), code);
  return inRunner(t, "python", command, ["-v", `${dir}:/changed:ro`, "-e", "PYTHONPATH=/changed"]);
}

// Tests that only say how they ended.
const ends = (how) => `
import unittest
def run(self, result=None):
    result.startTest(self)
    ${how}
    result.stopTest(self)
unittest.TestCase.run = run
unittest.TestSuite._handleClassSetUp = lambda *args: None
`;

test("each suite of Python runs exactly the pinned test, and doesn't pass without signxline", async (t) => {
  assert.deepEqual(Object.keys(tests), ["1", "2", "10"]);
  for (const [scenario, [name, ...more]] of Object.entries(tests)) {
    assert.deepEqual(more, []);
    const named = await changed(t, ends("result.addSuccess(self)"), ["suite", scenario]);
    assert.deepEqual(named, { status: 0, lines: [JSON.stringify({ name, result: "pass" })] });
    const { status, lines } = await inRunner(t, "python", ["suite", scenario]);
    assert.equal(status, 1);
    assert.deepEqual(lines.map((line) => JSON.parse(line).result), ["fail"]);
  }
  assert.deepEqual(await inRunner(t, "python", ["suite", "3"]), { status: 2, lines: [""] });
});

test("a test of Python that didn't pass is told as a failure, however it ended", async (t) => {
  const [name] = tests[1];
  for (const [how, message] of [
    ['result.addSkip(self, "not today")', /^skipped: not today$/],
    ["result.addExpectedFailure(self, (ValueError, ValueError('no'), None))", /^ValueError: no$/],
    ["result.addUnexpectedSuccess(self)", /^passed, which it was expected not to$/],
  ]) {
    const { status, lines } = await changed(t, ends(how), ["suite", "1"]);
    assert.equal(status, 1, how);
    assert.equal(lines.length, 1);
    const { error, ...said } = JSON.parse(lines[0]);
    assert.deepEqual(said, { name, result: "fail" });
    assert.match(error.message, message);
  }
  // Nothing is said, so nothing was run.
  assert.deepEqual(await changed(t, ends("pass"), ["suite", "1"]), { status: 1, lines: [""] });
  // The whole class is left out before its tests start.
  const skipped = await changed(t, `
import unittest
unittest.TestSuite.run = lambda self, result, debug=False: result.addSkip(unittest.suite._ErrorHolder("the class"), "all")
`, ["suite", "1"]);
  assert.equal(skipped.status, 1);
  assert.deepEqual(skipped.lines.map((line) => JSON.parse(line).result), ["fail"]);
});

// What the harness gives a driver.
const input = {
  account: "a", basePath: "https://demo.docusign.net/restapi", token: "t", envelopeId: "e",
  signer: { email: "signer@example.test", name: "A Signer" }, copy: { email: "copy@example.test", name: "A Copy" },
  returnUrl: "https://app.example.test:4000/back/to?here=1",
};
const answer = async (t, code, scenario, more = {}) => {
  const { status, lines } = await changed(t, code, ["driver", scenario, JSON.stringify({ ...input, ...more })]);
  return { status, ...JSON.parse(lines.at(-1)) };
};

test("Python's driver gives what the example returned, in the names of the API, and adds nothing", async (t) => {
  const listed = (result) => `
from docusign_esign import EnvelopesApi, EnvelopeDocumentsResult, EnvelopeDocument
EnvelopesApi.list_documents_with_http_info = lambda self, account_id, envelope_id: (${result}, 200, {})
`;
  const documents = "EnvelopeDocumentsResult(envelope_id='e', envelope_documents=[EnvelopeDocument(document_id='1')])";
  assert.deepEqual(await answer(t, listed(documents), "7"), {
    status: 0, envelopeId: "e", data: { envelopeId: "e", envelopeDocuments: [{ documentId: "1" }] },
  });
  assert.deepEqual((await answer(t, listed("EnvelopeDocumentsResult()"), "7")).data, {});
  assert.ok(!Object.hasOwn(await answer(t, listed("None"), "7"), "data"));
});

test("Python's driver passes on the address to return to, and the link that the example got", async (t) => {
  const code = `
from types import SimpleNamespace
from docusign_esign import EnvelopesApi
EnvelopesApi.create_envelope_with_http_info = lambda self, account_id, envelope_definition: (
    SimpleNamespace(envelope_id="new"), 201, {})
EnvelopesApi.create_recipient_view_with_http_info = lambda self, account_id, envelope_id, recipient_view_request: (
    SimpleNamespace(url="https://x.example.test/?to=" + recipient_view_request.return_url), 201, {})
`;
  for (const scenario of ["1", "10"]) {
    assert.deepEqual(await answer(t, code, scenario, { envelopeId: undefined }), {
      status: 0, envelopeId: "new", url: `https://x.example.test/?to=${input.returnUrl}`,
    });
  }
});

test("Python's driver tells an error as its answer", async (t) => {
  const { status, lines } = await inRunner(t, "python", ["driver", "14", "{}"]);
  assert.deepEqual([status, JSON.parse(lines.at(-1))], [1, { error: "no driver for scenario 14" }]);
  // The answer of a server that refuses, as the SDK and as Requests have it.
  const refused = await answer(t, `
from docusign_esign import EnvelopesApi
from docusign_esign.client.api_exception import ApiException
def refuse(self, account_id, envelope_id):
    error = ApiException(status=404, reason="Not Found")
    error.body = b'{"errorCode":"ENVELOPE_DOES_NOT_EXIST"}'
    raise error
EnvelopesApi.get_envelope_with_http_info = refuse
`, "5");
  assert.deepEqual(refused, { status: 1, error: 'Not Found: 404 {"errorCode":"ENVELOPE_DOES_NOT_EXIST"}' });
  const binary = await answer(t, `
import requests
from types import SimpleNamespace
requests.post = lambda **request: SimpleNamespace(status_code=400, json=lambda: {"errorCode": "INVALID"})
`, "3");
  assert.deepEqual(binary, { status: 1, error: 'the example got: 400 {"errorCode": "INVALID"}' });
});
