// One request at a time because OpenSSL updates a shared serial number.
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { createServer } from "node:http";

writeFileSync("/tmp/serial", "01\n");
createServer(async (request, response) => {
  try {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    writeFileSync("/tmp/request", Buffer.concat(chunks));
    const reply = execFileSync("openssl", ["ts", "-reply", "-config", "config", "-queryfile", "/tmp/request"],
      { timeout: 300_000 });
    response.writeHead(200, { "content-type": "application/timestamp-reply" }).end(reply);
  } catch {
    response.writeHead(500).end();
  }
}).listen(8080, "0.0.0.0");
