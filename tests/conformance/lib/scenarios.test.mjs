// The checks of the scenarios, against answers made up here. Each must be able
// to fail.

import assert from "node:assert/strict";
import { test } from "node:test";
import { answerOf, runWithStandIn, WAITS } from "./scenarios.mjs";

const ID = "6f9619ff-8b86-4011-b42d-00c04fc964ff";
const OTHER = "11111111-8b86-4011-b42d-00c04fc964ff";

// Stands in for signxline and for an example that works. `api` answers from the
// one envelope that was made, and `call` gives what `api` gives.
function world() {
  let made;
  const state = { folder: "sentitems", status: "sent" };
  const envelope = () => ({ envelopeId: ID, status: state.status });
  const answers = {
    [`/envelopes/${ID}`]: envelope,
    [`/envelopes/${ID}/recipients`]: () => made.recipients,
    [`/envelopes/${ID}/documents`]: () => ({ envelopeId: ID, envelopeDocuments: made.documents }),
    [`/envelopes/${ID}/custom_fields`]: () => made.customFields,
  };
  const folder = (name) => ({ folders: [{ folderItems: state.folder === name ? [envelope()] : [] }] });
  const get = async (path) => {
    if (path.startsWith("/folders/")) {
      return folder(path.slice("/folders/".length));
    }
    if (path.startsWith("/envelopes?from_date=")) {
      return { envelopes: state.folder === "recyclebin" ? [] : [envelope()] };
    }
    return structuredClone(answers[path]());
  };
  const post = async (path, body) => {
    assert.equal(path, "/envelopes");
    made = body;
    return { envelopeId: ID };
  };
  const reads = { 4: "/envelopes?from_date=x", 5: "", 6: "/recipients", 7: "/documents", 12: "/custom_fields" };
  const call = (scenario) => async ({ envelopeId, folderName }) => {
    if (scenario !== 13) {
      return { data: await get(scenario === 4 ? reads[4] : `/envelopes/${envelopeId}${reads[scenario]}`) };
    }
    Object.assign(state, { folder: folderName ? "sentitems" : "recyclebin", status: "voided" });
    return { data: { envelopes: [{ envelopeId }] } };
  };
  return { api: { get, post }, call, state };
}

const RUN = [4, 5, 6, 7, 12, 13];

test("each scenario is checked, or waits for a plan", () => {
  const all = [...RUN, ...Object.keys(WAITS).map(Number)].sort((a, b) => a - b);
  assert.deepEqual(all, Array.from({ length: 13 }, (_, i) => i + 1));
});

for (const scenario of RUN) {
  test(`scenario ${scenario} passes with the right answers`, async () => {
    const { api, call } = world();
    await runWithStandIn(scenario, call(scenario), api);
  });
}

// What is wrong with an answer, by scenario.
const WRONG = {
  4: {
    "another envelope": (data) => (data.envelopes[0].envelopeId = OTHER),
    "the envelope twice": (data) => data.envelopes.push(data.envelopes[0]),
    "another status": (data) => (data.envelopes[0].status = "created"),
    "no list": (data) => delete data.envelopes,
  },
  5: {
    "another envelope": (data) => (data.envelopeId = OTHER),
    "another status": (data) => (data.status = "completed"),
  },
  6: {
    "no carbon copy": (data) => delete data.carbonCopies,
    "another signer": (data) => (data.signers[0].email = "other@example.test"),
    "a signer too many": (data) => data.signers.push(data.signers[0]),
  },
  7: {
    "another envelope": (data) => (data.envelopeId = OTHER),
    "another order": (data) => data.envelopeDocuments.reverse(),
    "another name": (data) => (data.envelopeDocuments[0].name = "x"),
    "a document less": (data) => data.envelopeDocuments.pop(),
  },
  12: {
    "another value": (data) => (data.textCustomFields[0].value = "1"),
    "no field": (data) => (data.textCustomFields = []),
  },
};
for (const [scenario, changes] of Object.entries(WRONG)) {
  for (const [what, change] of Object.entries(changes)) {
    test(`scenario ${scenario} fails with ${what}, from the example or in a plain request`, async () => {
      const number = Number(scenario);
      const example = world();
      const wrongly = async (input) => {
        const answer = structuredClone(await example.call(number)(input));
        change(answer.data);
        return answer;
      };
      await assert.rejects(runWithStandIn(number, wrongly, example.api), /^Error: the example/);

      const plain = world();
      let called = false;
      const call = async (input) => {
        const answer = await plain.call(number)(input);
        called = true;
        return answer;
      };
      const get = async (path) => {
        const answer = structuredClone(await plain.api.get(path));
        if (called) {
          change(answer);
        }
        return answer;
      };
      await assert.rejects(runWithStandIn(number, call, { ...plain.api, get }), /^Error: a plain request/);
    });
  }
}

test("a wrong answer is told, also if the plain request would fail later", async (t) => {
  const lost = [];
  const note = (error) => lost.push(error);
  process.on("unhandledRejection", note);
  t.after(() => process.off("unhandledRejection", note));
  for (const [scenario, changes] of Object.entries(WRONG)) {
    const number = Number(scenario);
    const { api, call } = world();
    const wrongly = async (input) => {
      const answer = structuredClone(await call(number)(input));
      Object.values(changes)[0](answer.data);
      return answer;
    };
    const get = () => new Promise((_, reject) => setTimeout(() => reject(new Error("too late")), 20));
    await assert.rejects(runWithStandIn(number, wrongly, { ...api, get }), /^Error: the example/);
  }
  await new Promise((resolve) => setTimeout(resolve, 60));
  assert.deepEqual(lost, []);
});

test("scenario 13 fails if an envelope isn't where it must be, or isn't voided", async () => {
  const attempt = (change) => {
    const { api, call, state } = world();
    const wrongly = async (input) => {
      const answer = await call(13)(input);
      return change(state, input, answer) ?? answer;
    };
    return runWithStandIn(13, wrongly, api);
  };
  await assert.rejects(attempt((state) => void (state.folder = "sentitems")), /after the example deleted it/);
  await assert.rejects(attempt((state) => void (state.status = "sent")), /after the example deleted it/);
  await assert.rejects(attempt((state) => void (state.folder = "recyclebin")), /after the example restored it/);
  await assert.rejects(
    attempt((state, { folderName }) => void (folderName && (state.status = "sent"))),
    /after the example restored it/,
  );
  await assert.rejects(attempt(() => ({ data: {} })), /deleted, as the example has it/);
  await assert.rejects(attempt((_, { folderName }) => (folderName ? { data: {} } : undefined)), /restored, as the example/);
});

test("the last line of a driver is its answer", () => {
  assert.deepEqual(answerOf('API calls remaining: 3\n{"data":{"a":1}}\n', 0).data, { a: 1 });
  assert.equal(answerOf('{"envelopeId":"1","url":"https://x.test/s/1"}', 0).envelopeId, "1");
  for (const text of ["", "done", '{"data":{"a":1}}\nmore', "null", "3", "[]", "{}"]) {
    assert.throws(() => answerOf(text, 0), /gave no answer/, text);
  }
  assert.throws(() => answerOf('{"error":"no way","data":{}}', 1), /the example failed: no way/);
  assert.throws(() => answerOf('{"data":{"a":1}}', 1), /ended with status 1/);
});
