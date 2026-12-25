import assert from "node:assert/strict";
import { test } from "node:test";

import { SETTINGS, TARGET, attempt, failed, median, read, summary } from "./lighthouse.mjs";

// What Lighthouse gives for a run in which the mark `usable` is at `usable`.
const report = ({ interactive = 1300, usable = 3500, ...more } = {}) => ({
  audits: {
    interactive: { numericValue: interactive },
    "largest-contentful-paint": { numericValue: 3400 },
    "user-timings": {
      details: {
        items: [
          { name: "fields", timingType: "Mark", startTime: 2000 },
          ...(usable === undefined ? [] : [{ name: "usable", timingType: "Mark", startTime: usable }]),
        ],
      },
    },
  },
  ...more,
});

const without = (id) => {
  const { audits } = report();
  delete audits[id];
  return { audits };
};

test("the profile is that of the spec", () => {
  assert.equal(TARGET, 5000);
  const { screenEmulation, throttling, throttlingMethod } = SETTINGS;
  assert.deepEqual([screenEmulation.width, screenEmulation.height], [390, 844]);
  assert.equal(screenEmulation.mobile, true);
  assert.equal(throttlingMethod, "devtools");
  assert.equal(throttling.cpuSlowdownMultiplier, 4);
  assert.equal(throttling.rttMs, 150);
  assert.equal(throttling.throughputKbps, 1600);
});

test("a page is ready at the later of the mark and `interactive`", () => {
  assert.equal(read(report({ interactive: 1300, usable: 9800 })).ready, 9800);
  assert.equal(read(report({ interactive: 4000, usable: 3500 })).ready, 4000);
  const { interactive, fields, largest } = read(report());
  assert.deepEqual([interactive, fields, largest], [1300, 2000, 3400]);
});

test("without the mark nothing takes its place", () => {
  const run = read({ audits: { ...report().audits, "user-timings": { details: { items: [] } } } });
  assert.equal(run.ready, undefined);
  assert.match(run.problem, /no mark `usable` within 15 s of the load event/);
  assert.equal(read(without("user-timings")).ready, undefined);
  const text = summary([run]);
  assert.match(text, /run 1: not measured/);
  assert.doesNotMatch(text, /ready \d/);
});

test("without `interactive` nothing takes its place, and Lighthouse's reason is given", () => {
  assert.equal(read(without("interactive")).ready, undefined);
  assert.equal(read(report({ interactive: Number.NaN })).ready, undefined);
  const { audits } = report();
  audits.interactive = { errorMessage: "NO_TTI_CPU_IDLE_PERIOD" };
  const run = read({ audits });
  assert.equal(run.ready, undefined);
  assert.match(run.problem, /NO_TTI_CPU_IDLE_PERIOD/);
});

test("a page that failed is not measured", () => {
  const runtimeError = { code: "ERRORED_DOCUMENT_REQUEST", message: "status 404" };
  const run = read(report({ runtimeError }));
  assert.equal(run.ready, undefined);
  assert.match(run.problem, /status 404/);
});

test("the median", () => {
  assert.equal(median([3000, 1000, 2000]), 2000);
  assert.equal(median([1000, 2000]), 1500);
  assert.equal(median([1000]), 1000);
});

test("the summary counts the valid runs, and a slow page is no failure", () => {
  const runs = [
    read(report({ usable: 9000 })),
    { problem: "the browser is gone" },
    read(report({ usable: 9100 })),
  ];
  const text = summary(runs);
  assert.match(text, /run 2: not measured: the browser is gone/);
  assert.match(text, /ready after 9050 ms, the median of 2 valid runs of 3/);
  assert.match(text, /target.* 5000 ms/);
  assert.equal(failed(runs), false);
});

test("the browser of a lost run is closed before the next one", async () => {
  const steps = [];
  const start = async () => ({ close: async () => steps.push("closed") });
  // Lighthouse never comes back.
  const look = () => new Promise(() => steps.push("started"));
  const run = await attempt("http://localhost", Promise.reject(new Error("gone")), { start, look });
  assert.deepEqual(steps, ["started", "closed"]);
  assert.equal(run.problem, "gone");
});

test("only a measurement without any valid run fails", () => {
  const runs = [{ problem: "a" }, { problem: "b" }];
  assert.equal(failed(runs), true);
  assert.match(summary(runs), /nothing could be measured/);
});

test("runs that differ by more than 20 % are named", () => {
  const of = (...times) => summary(times.map((usable) => read(report({ usable }))));
  assert.match(of(3000, 3700), /more than 20 %/);
  assert.doesNotMatch(of(3000, 3500), /more than 20 %/);
});
