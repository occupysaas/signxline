import assert from "node:assert/strict";
import { test } from "node:test";
import { probeAgainst } from "./network.mjs";

test("a lost control after isolation is inconclusive", async () => {
  const calls = [];
  await assert.rejects(probeAgainst("p", [[{ address: "outside", port: 1 }]], "control",
    async () => [{ running: true, service: "server", name: "server", networks: { shared: { IPAddress: "ip" } } }],
    async name => {
      calls.push(name);
      return { inside: true, reached: calls.length === 1 ? ["outside"] : [] };
    }), /nothing is shown/);
  assert.deepEqual(calls.slice(0, 3), ["control", "server", "control"]);
});
