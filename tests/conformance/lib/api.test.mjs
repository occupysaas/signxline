import assert from "node:assert/strict";
import { generateKeyPairSync, verify } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { connect } from "./api.mjs";
import { dockerInFront, folder } from "./fixture.mjs";
import { secrets } from "./secrets.mjs";

const TOKEN = "q7Vd-Tz0_kPmW2nXbY4cHsJfR9uLaE1oGiN5tQ3xZ8w";

test("the assertion and the token are secrets of the run, and in no command", async (t) => {
  const dir = folder(t);
  const [commands, requests] = [join(dir, "commands"), join(dir, "requests")];
  const PATH = dockerInFront(dir, `echo "$*" >> '${commands}'
    request="$(cat)"
    echo "$request" >> '${requests}'
    case "$request" in
      */oauth/token*) echo '{"status":200,"body":"{\\"access_token\\":\\"${TOKEN}\\"}"}' ;;
      */envelopes/1*) echo '{"status":200,"body":"{\\"envelopeId\\":\\"1\\"}"}' ;;
      *) echo '{"status":404,"body":"no such thing"}' ;;
    esac`);
  const before = process.env.PATH;
  process.env.PATH = PATH;
  t.after(() => (process.env.PATH = before));

  const { publicKey, privateKey } = generateKeyPairSync("rsa", { modulusLength: 2048 });
  const api = await connect("client", { account: "a", user: "u", integrationKey: "k" }, privateKey);
  assert.equal(api.token, TOKEN);
  assert.deepEqual(await api.get("/envelopes/1"), { envelopeId: "1" });
  await assert.rejects(api.get("/envelopes/2"), /GET https:.*\/envelopes\/2: 404 no such thing/);

  const sent = readFileSync(requests, "utf8").trim().split("\n").map((line) => JSON.parse(line));
  const assertion = new URLSearchParams(sent[0].body).get("assertion");
  const [head, claims, signature] = assertion.split(".");
  assert.ok(verify("sha256", Buffer.from(`${head}.${claims}`), publicKey, Buffer.from(signature, "base64url")));
  assert.equal(sent[1].headers.authorization, `Bearer ${TOKEN}`);
  assert.deepEqual(secrets(), [assertion, TOKEN]);
  assert.ok(!readFileSync(commands, "utf8").includes(TOKEN));
});
