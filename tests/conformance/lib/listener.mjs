// A server that a run must not be able to reach: `node listener.mjs [address]`,
// on every address of its place without one. It prints a line of JSON with its
// port and the addresses there, and accepts connections until it is stopped.

import { createServer } from "node:net";
import { networkInterfaces } from "node:os";

const addresses = Object.values(networkInterfaces()).flat().filter(({ internal }) => !internal);
const server = createServer((socket) => socket.end());
server.listen(0, process.argv[2], () => {
  console.log(JSON.stringify({ port: server.address().port, addresses: addresses.map(({ address }) => address) }));
});
