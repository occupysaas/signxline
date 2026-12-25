import assert from "node:assert/strict";
import { test } from "node:test";

import { LIMIT, SETTINGS, median, spread, timeOf, verdict } from "./lighthouse.mjs";

const report = (numericValue, more) => ({
  requestedUrl: "http://127.0.0.1/",
  finalDisplayedUrl: "http://127.0.0.1/",
  audits: { interactive: { numericValue } },
  ...more,
});

test("the profile is that of the spec", () => {
  assert.equal(LIMIT, 5000);
  const { screenEmulation, throttling, throttlingMethod } = SETTINGS;
  assert.deepEqual([screenEmulation.width, screenEmulation.height], [390, 844]);
  assert.equal(screenEmulation.mobile, true);
  assert.equal(throttlingMethod, "devtools");
  assert.equal(throttling.cpuSlowdownMultiplier, 4);
  assert.equal(throttling.rttMs, 150);
  assert.equal(throttling.throughputKbps, 1600);
});

test("the time is that of the audit", () => {
  assert.equal(timeOf(report(1234.5)), 1234.5);
});

test("a report without the time is an error, never a pass", () => {
  for (const [what, broken] of Object.entries({
    "no audit": report(0, { audits: {} }),
    "no audits": report(0, { audits: undefined }),
    "an audit with an error": report(undefined),
    "no number": report(Number.NaN),
    "a page that failed": report(1000, {
      runtimeError: { code: "ERRORED_DOCUMENT_REQUEST", message: "status 404" },
    }),
  })) {
    assert.throws(() => timeOf(broken), what);
  }
});

test("the error has Lighthouse's own reason", () => {
  const audits = { interactive: { numericValue: undefined, errorMessage: "NO_FCP" } };
  assert.throws(() => timeOf(report(0, { audits })), /NO_FCP/);
});

test("the median of the runs decides", () => {
  assert.equal(median([3000, 1000, 2000]), 2000);
  assert.equal(verdict([5000, 9000, 1000]), true);
  assert.equal(verdict([5001, 5001, 1000]), false);
  // Fewer runs than three are not enough.
  assert.throws(() => verdict([1000, 1000]));
});

test("the spread is that between the slowest and the fastest run", () => {
  assert.equal(spread([1000, 1250, 1100]), 0.25);
});
