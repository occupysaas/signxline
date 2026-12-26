// A server that a run must not be able to reach: `node listener.mjs [address]`,
// on every address of its place without one. It prints a line of JSON with its
// port and the addresses there, and accepts connections until it is stopped.
//
// It runs apart from the harness, which can't stop it if it is killed. So it
// also ends when its input closes, and after an hour in any case. The probe
// checks at its end that it was still there.

import { createServer } from "node:net";
import { networkInterfaces } from "node:os";

const addresses = Object.values(networkInterfaces()).flat().filter(({ internal }) => !internal);
const server = createServer((socket) => socket.end());
const end = () => process.exit();
setTimeout(end, 60 * 60_000);
process.stdin.on("end", end).on("error", end).resume();
server.listen(0, process.argv[2], () => {
  console.log(JSON.stringify({ port: server.address().port, addresses: addresses.map(({ address }) => address) }));
});
