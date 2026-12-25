// Measures when a page can be used on a slow phone (Plan 1.5 spec §1.1).
//
//   node e2e/lighthouse.mjs [<url>]
//
// Without an address, it serves and measures the sample page in `dist-sample`.
// Exit code 0, or 1 if the median of three runs is over 5000 ms, or a run has no time.
//
// The browser is the one of playwright-core (`npx playwright-core install chromium`),
// or the one that SIGNING_UI_CHROMIUM names.

import { existsSync, readFileSync, realpathSync } from "node:fs";
import { createServer } from "node:http";
import { loadavg } from "node:os";
import { extname, join, normalize } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import lighthouse from "lighthouse";
import { chromium } from "playwright-core";

export const LIMIT = 5000;
const RUNS = 3;

// Fast 3G. The browser delays whole requests and knows no connections, so Lighthouse
// has factors that stand for the round trips of a connection and for its overhead:
// 3.75 and 0.9 (`throttling` in its constants).
const RTT = 150;
const DOWN = 1600;
const UP = 750;

export const SETTINGS = {
  onlyAudits: [
    "interactive",
    "first-contentful-paint",
    "largest-contentful-paint",
    "total-blocking-time",
    "user-timings",
  ],
  formFactor: "mobile",
  screenEmulation: { mobile: true, width: 390, height: 844, deviceScaleFactor: 3, disabled: false },
  // Really slowed down, not calculated from a fast load.
  throttlingMethod: "devtools",
  throttling: {
    cpuSlowdownMultiplier: 4,
    rttMs: RTT,
    throughputKbps: DOWN,
    requestLatencyMs: RTT * 3.75,
    downloadThroughputKbps: DOWN * 0.9,
    uploadThroughputKbps: UP * 0.9,
  },
};

export function timeOf(report) {
  if (report.runtimeError) {
    throw new Error(`the page failed: ${report.runtimeError.code} ${report.runtimeError.message}`);
  }
  const time = report.audits?.interactive?.numericValue;
  if (!Number.isFinite(time)) {
    const reason = report.audits?.interactive?.errorMessage ?? "it is missing";
    throw new Error(`Lighthouse gave no time for the audit \`interactive\`: ${reason}`);
  }
  return time;
}

export function median(times) {
  return times.toSorted((a, b) => a - b)[Math.floor(times.length / 2)];
}

export function spread(times) {
  return Math.max(...times) / Math.min(...times) - 1;
}

export function verdict(times) {
  if (times.length < RUNS) {
    throw new Error(`${times.length} runs, but ${RUNS} are needed`);
  }
  return median(times) <= LIMIT;
}

const TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript",
  ".css": "text/css",
  ".json": "application/json",
  ".png": "image/png",
};

// The headers and the gzipped files are those of the server's own (`assets.rs`).
const POLICY =
  "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' blob: data:; " +
  "font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

async function serveSample() {
  const folder = fileURLToPath(new URL("../dist-sample/", import.meta.url));
  const server = createServer((request, response) => {
    const path = new URL(request.url, "http://localhost").pathname;
    const name = path === "/" ? "index.html" : normalize(path.replace(/^\/signing\//, "/"));
    const file = join(folder, name);
    if (!existsSync(file) || !(extname(file) in TYPES)) {
      response.writeHead(404).end();
      return;
    }
    const gzip = existsSync(`${file}.gz`);
    response.writeHead(200, {
      "content-type": TYPES[extname(file)],
      "content-security-policy": POLICY,
      "cache-control": path === "/" ? "no-store" : "public, max-age=31536000, immutable",
      ...(gzip && { "content-encoding": "gzip" }),
    });
    response.end(readFileSync(gzip ? `${file}.gz` : file));
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return { url: `http://127.0.0.1:${server.address().port}/`, close: () => server.close() };
}

function launch(port) {
  return chromium.launch({
    executablePath: process.env.SIGNING_UI_CHROMIUM || undefined,
    args: port ? [`--remote-debugging-port=${port}`] : [],
  });
}

// Shows that the sample is what it should be, so that no empty page is measured.
async function checkSample(url) {
  const browser = await launch();
  try {
    const page = await browser.newPage({ viewport: { width: 390, height: 844 } });
    const problems = [];
    page.on("console", (message) => message.type() === "error" && problems.push(message.text()));
    page.on("pageerror", (error) => problems.push(error.message));
    page.on("request", (request) => {
      if (!request.url().startsWith(url) && !request.url().startsWith("data:")) {
        problems.push(`a request to ${request.url()}`);
      }
    });
    await page.goto(url, { waitUntil: "networkidle" });
    const [width, fields] = await page.evaluate(() => [
      document.querySelector("img")?.naturalWidth,
      document.querySelectorAll("input").length,
    ]);
    if (width !== 960 || fields !== 50) {
      problems.push(`an image ${width} px wide and ${fields} fields`);
    }
    if (problems.length > 0) {
      throw new Error(`the sample page is not right: ${problems.join("; ")}`);
    }
    console.log(`Chromium ${browser.version()}; one image of 960 px, 50 fields`);
  } finally {
    await browser.close();
  }
}

function freePort() {
  return new Promise((resolve) => {
    const server = createServer().listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

// Each run has a new browser, so its cache is empty.
async function measure(url) {
  const port = await freePort();
  const browser = await launch(port);
  try {
    const result = await lighthouse(url, { port, output: "json", logLevel: "error" }, {
      extends: "lighthouse:default",
      settings: SETTINGS,
    });
    return result.lhr;
  } finally {
    await browser.close();
  }
}

async function main([given]) {
  const sample = given ? undefined : await serveSample();
  const url = given ?? sample.url;
  try {
    if (sample) {
      await checkSample(url);
    }
    const times = [];
    for (let run = 1; run <= RUNS; run++) {
      const report = await measure(url);
      times.push(timeOf(report));
      const other = (id) => Math.round(report.audits[id]?.numericValue);
      const marks = report.audits["user-timings"]?.details?.items ?? [];
      const fields = marks.find((mark) => mark.name === "fields");
      // The other times only inform. A page that shows something before its fields
      // can be "interactive" too early.
      console.log(
        `run ${run}: interactive ${Math.round(times.at(-1))} ms; ` +
          (fields ? `fields there ${Math.round(fields.startTime)}, ` : "") +
          `first paint ${other("first-contentful-paint")}, largest ${other("largest-contentful-paint")}, ` +
          `blocked ${other("total-blocking-time")}; load of this machine ${loadavg()[0].toFixed(1)}`,
      );
    }
    console.log(`median: ${Math.round(median(times))} ms; the budget is ${LIMIT}`);
    if (spread(times) > 0.2) {
      console.log("The runs differ by more than 20 %: this machine is busy. Repeat this later.");
    }
    return verdict(times) ? 0 : 1;
  } finally {
    sample?.close();
  }
}

// Only when started directly, not when a test imports it.
if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
  process.exitCode = await main(process.argv.slice(2));
}
