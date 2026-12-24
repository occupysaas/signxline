// The server that a run must not be able to reach: `node listener.mjs <address>`.
// It prints its port and accepts connections until it is stopped.

import { createServer } from "node:net";

const server = createServer((socket) => socket.end());
server.listen(0, process.argv[2], () => console.log(server.address().port));
