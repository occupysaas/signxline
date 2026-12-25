// The scenarios (Plan 1.8 spec, section 4): what each one asks of an example,
// and what must be true afterwards.
//
// An example's own answer is never enough: each check also looks with a plain
// request (`api.mjs`).

import { isDeepStrictEqual } from "node:util";
import { USES } from "./results.mjs";

// What the examples' pages would get from the person.
export const PEOPLE = {
  signer: { email: "signer@example.test", name: "Conformance Signer" },
  copy: { email: "copy@example.test", name: "Conformance Copy" },
};

// The plans that these need and that aren't built yet (spec, section 8). They
// are not run, whatever else they would show.
export const WAITS = {
  1: "waits for Plan 1.5 (signing) and Plan 1.6 (sealed files)",
  2: "waits for Plan 1.5 (signing) and Plan 1.6 (sealed files)",
  3: "waits for Plan 1.4b (tabs)",
  8: "waits for Plan 1.6 (downloads)",
  9: "waits for Plan 1.4b (tabs) and Plan 1.5 (signing)",
  10: "waits for Plan 1.4b (tabs), Plan 1.5 (signing) and Plan 1.6 (sealed files)",
  11: "waits for Plan 1.5 (signing) and Plan 1.6 (sealed files)",
};

// --- Stand-in envelopes, until the examples' own can be used

// A page with one line of text.
function plainPdf(text) {
  const content = `BT /F1 18 Tf 72 720 Td (${text}) Tj ET`;
  const objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
    `<< /Length ${content.length} >>\nstream\n${content}\nendstream`,
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
  ];
  let pdf = "%PDF-1.4\n";
  let table = `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
  objects.forEach((object, i) => {
    table += `${String(pdf.length).padStart(10, "0")} 00000 n \n`;
    pdf += `${i + 1} 0 obj\n${object}\nendobj\n`;
  });
  const start = pdf.length;
  return `${pdf}${table}trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${start}\n%%EOF\n`;
}

const pdf = (documentId, name) => ({
  documentId, name, fileExtension: "pdf", documentBase64: Buffer.from(plainPdf(name)).toString("base64"),
});
const signer = { ...PEOPLE.signer, recipientId: "1", routingOrder: "1" };
const copy = { ...PEOPLE.copy, recipientId: "2", routingOrder: "2" };
const SALARY = { name: "salary", value: "123000", required: "false", show: "true" };

// By the scenario whose envelope each stands in for. The IDs of the second one
// are not in the order of the documents.
const STAND_INS = {
  1: { documents: [pdf("3", "Lorem Ipsum")], recipients: { signers: [{ ...signer, clientUserId: "1000" }] } },
  2: {
    documents: [pdf("2", "Order acknowledgement"), pdf("1", "Battle Plan"), pdf("3", "Lorem Ipsum")],
    recipients: { signers: [signer], carbonCopies: [copy] },
  },
  10: {
    documents: [pdf("1", "Salary")],
    recipients: { signers: [{ ...signer, clientUserId: "1000" }] },
    customFields: { textCustomFields: [SALARY] },
  },
  13: { documents: [pdf("1", "Lorem Ipsum")], recipients: { signers: [signer] } },
};

// --- The checks

function same(what, found, wanted) {
  if (!isDeepStrictEqual(found, wanted)) {
    throw new Error(`${what}: ${JSON.stringify(found)}, and not ${JSON.stringify(wanted)}`);
  }
}
const pick = (names) => (value) => Object.fromEntries(names.map((name) => [name, value[name]]));
const ids = (items) => (items ?? []).map(({ envelopeId }) => envelopeId);

// The same check for what the example got and for what a plain request gets. The
// request starts only then: if the first check failed, nobody would wait for it.
const both = async (data, read, check) => {
  check("the example", data);
  check("a plain request", await read());
};
const lastDay = () => `/envelopes?from_date=${new Date(Date.now() - 86_400_000).toISOString()}`;

// Each gets `call`, which runs the example with what its page would give it,
// `api`, and the envelope: its ID and what it was made from.
const CHECKS = {
  4: async ({ call, api, envelopeId }) => {
    const { data } = await call({});
    await both(data, () => api.get(lastDay()), (who, { envelopes }) => {
      const found = (envelopes ?? []).filter((envelope) => envelope.envelopeId === envelopeId);
      same(`${who}: the envelope in the list`, found.map(({ status }) => status), ["sent"]);
    });
  },
  5: async ({ call, api, envelopeId }) => {
    const { data } = await call({ envelopeId });
    await both(data, () => api.get(`/envelopes/${envelopeId}`), (who, envelope) =>
      same(who, pick(["envelopeId", "status"])(envelope), { envelopeId, status: "sent" }),
    );
  },
  6: async ({ call, api, envelopeId, made }) => {
    const { data } = await call({ envelopeId });
    await both(data, () => api.get(`/envelopes/${envelopeId}/recipients`), (who, recipients) => {
      for (const kind of ["signers", "carbonCopies"]) {
        const names = ["email", "name", "recipientId", "routingOrder"];
        same(`${who}: ${kind}`, (recipients[kind] ?? []).map(pick(names)), made.recipients[kind].map(pick(names)));
      }
    });
  },
  7: async ({ call, api, envelopeId, made }) => {
    const { data } = await call({ envelopeId });
    await both(data, () => api.get(`/envelopes/${envelopeId}/documents`), (who, documents) => {
      same(`${who}: the envelope`, documents.envelopeId, envelopeId);
      const names = pick(["documentId", "name"]);
      same(`${who}: the documents`, (documents.envelopeDocuments ?? []).map(names), made.documents.map(names));
    });
  },
  12: async ({ call, api, envelopeId }) => {
    const { data } = await call({ envelopeId });
    await both(data, () => api.get(`/envelopes/${envelopeId}/custom_fields`), (who, { textCustomFields }) =>
      same(`${who}: the text fields`, (textCustomFields ?? []).map(pick(Object.keys(SALARY))), [SALARY]),
    );
  },
  13: async ({ call, api, envelopeId }) => {
    const places = async (what, wanted) => {
      const has = async (folder) => {
        const [{ folderItems }] = (await api.get(`/folders/${folder}`)).folders;
        return ids(folderItems).includes(envelopeId);
      };
      const found = {
        "in the bin": await has("recyclebin"),
        "in Sent Items": await has("sentitems"),
        "in the list of envelopes": ids((await api.get(lastDay())).envelopes).includes(envelopeId),
        status: (await api.get(`/envelopes/${envelopeId}`)).status,
      };
      same(what, found, wanted);
    };
    const [sent, deleted, restored] = [[false, "sent"], [true, "voided"], [false, "voided"]].map(([bin, status]) => ({
      "in the bin": bin, "in Sent Items": !bin, "in the list of envelopes": !bin, status,
    }));
    await places("before", sent);
    same("deleted, as the example has it", ids((await call({ envelopeId })).data?.envelopes), [envelopeId]);
    await places("after the example deleted it", deleted);
    const back = await call({ envelopeId, folderName: "Sent Items" });
    same("restored, as the example has it", ids(back.data?.envelopes), [envelopeId]);
    await places("after the example restored it", restored);
  },
};

// Runs a scenario that waits for nothing, with an envelope made here. Throws if
// anything isn't as it must be.
export async function runWithStandIn(scenario, call, api) {
  const standIn = STAND_INS[USES[scenario] ?? scenario];
  const made = { emailSubject: `Stand-in for scenario ${scenario}`, status: "sent", ...standIn };
  const { envelopeId } = await api.post("/envelopes", made);
  await CHECKS[scenario]({ call, api, envelopeId, made });
}

// What a driver answered: the last line it printed. `status` is how it ended.
export function answerOf(stdout, status) {
  const line = stdout.trim().split("\n").at(-1);
  let answer;
  try {
    answer = JSON.parse(line);
  } catch {
    throw new Error(`the driver gave no answer: ${JSON.stringify(line)}`);
  }
  if (typeof answer?.error === "string") {
    throw new Error(`the example failed: ${answer.error}`);
  }
  if (!answer || typeof answer !== "object" || !(answer.data || answer.envelopeId)) {
    throw new Error(`the driver gave no answer: ${JSON.stringify(line)}`);
  }
  if (status !== 0) {
    throw new Error(`the driver ended with status ${status}, after an answer`);
  }
  return answer;
}

// The links in what a driver said, whatever else is wrong with it.
export function linksOf(stdout) {
  return stdout.split("\n").flatMap((line) => {
    try {
      const url = JSON.parse(line)?.url;
      return typeof url === "string" ? [url] : [];
    } catch {
      return [];
    }
  });
}
