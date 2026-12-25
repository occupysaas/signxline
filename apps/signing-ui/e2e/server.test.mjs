import assert from "node:assert/strict";
import test from "node:test";
import { link, origin } from "./server.mjs";

test("mail links come from the right recipient and survive MIME wrapping", () => {
  const url = origin + "/s/test_token-1";
  for (const [encoding, body] of [
    ["7bit", url],
    ["quoted-printable", url.replace("_", "=\r\n=5F")],
    ["base64", Buffer.from(url).toString("base64")],
  ]) {
    const mail = [
      "To: Test <box@example.test>", 'Content-Type: multipart/alternative; boundary="parts"',
      "", "--parts", "Content-Type: text/plain", "Content-Transfer-Encoding: " + encoding,
      "", body, "--parts--",
    ].join("\r\n");
    assert.equal(link(mail, "other@example.test"), undefined);
    assert.equal(link(mail, "box@example.test"), url);
  }
});
