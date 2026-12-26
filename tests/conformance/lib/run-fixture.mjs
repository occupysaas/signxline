// Runs the whole harness, with an example of the tests' own in the place of a language.

import assert from "node:assert/strict";
import { harnessWith as fixture, leftovers } from "./fixture.mjs";

// What a language's program does first: it gets a token with the JWT grant, is
// told the address of the REST API, and uses it as it is, without a port.
export const CLIENT = `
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

export const assertGone = (run, { temporary }) => assert.deepEqual(leftovers(run.project(), temporary), []);

// An example's driver that asks signxline itself. It also says what it knows:
// its token, a link, and the key, whole and line by line. `answer` is what it
// tells of the envelope.
export const driver = (answer) => `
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
export function harnessWith(t, language, build, files) {
  return fixture(t, language, driver("data") + "\n" + build, files);
}
