import assert from "node:assert/strict";
import { test } from "node:test";
import { isMistake, run, serve } from "./command.mjs";
import { keep } from "./secrets.mjs";

const token = "q7Vd-Tz0_kPmW2nXbY4cHsJfR9uLaE1oGiN5tQ3xZ8w";

test("what a failed program says is redacted before it is cut", async () => {
  // The cut would go through the link's token, and leave its end.
  const script = `echo "GET /s/${token}${" x".repeat(985)}" >&2; exit 7`;
  for (const start of [run, serve]) {
    await assert.rejects(start("sh", ["-c", script]), (error) => {
      assert.match(error.message, /7/);
      assert.ok(!error.message.includes(token.slice(-10)), error.message.slice(0, 100));
      return true;
    });
  }
});

test("a secret of the run doesn't show in an error, whatever it looks like", async () => {
  await assert.rejects(run("sh", ["-c", "echo no hunter2-hunter2 >&2; exit 1"]), /no hunter2-hunter2/);
  keep("hunter2-hunter2");
  await assert.rejects(run("sh", ["-c", "echo no hunter2-hunter2 >&2; exit 1"]), /no \[removed\]$/);
  assert.throws(() => keep("4711a"), /at least 6/);
});

// Only a mistake in the harness can throw there. The mock makes one for these programs alone.
test("an exception in a handler is the error of the program that was started", async (t) => {
  const { trim } = String.prototype;
  t.mock.method(String.prototype, "trim", function () {
    if (this.includes("unreadable")) {
      throw new Error("can't be read");
    }
    return trim.call(this);
  });
  const late = (promise) =>
    Promise.race([promise, new Promise((_, reject) => setTimeout(reject, 2000, new Error("no end")).unref())]);
  const lost = [];
  const note = (error) => lost.push(error.message);
  process.on("uncaughtException", note);
  t.after(() => process.off("uncaughtException", note));
  for (const start of [run, serve]) {
    await assert.rejects(late(start("sh", ["-c", "echo unreadable >&2; exit 1"])), /^Error: can't be read$/, start.name);
  }
  assert.deepEqual(lost, []);
});

// In a program of its own, as the test runner takes such an exception for itself.
test("an exception in a handler is not lost after the program has started", async () => {
  const script = `
    import { isMistake, serve } from ${JSON.stringify(new URL("command.mjs", import.meta.url).href)};
    const { trim } = String.prototype;
    String.prototype.trim = function () {
      if (this.includes("unreadable")) throw new Error("can't be read");
      return trim.call(this);
    };
    process.on("uncaughtException", (error) => console.log("told:", error.message, isMistake(error)));
    console.log((await serve("sh", ["-c", "echo ready; sleep 0.2; echo unreadable >&2; exit 1"])).line);`;
  const { stdout } = await run(process.execPath, ["--input-type=module", "-e", script]);
  assert.equal(stdout.toString(), "ready\ntold: can't be read true\n");
});

test("only an exception in a handler is a mistake of the harness", async (t) => {
  const running = run("true", []);
  // Only its handlers come after this.
  const { mock } = t.mock.method(Buffer, "concat", () => {
    throw new Error("can't be joined");
  });
  await assert.rejects(running, (error) => isMistake(error));
  mock.restore();
  await assert.rejects(run("false", []), (error) => !isMistake(error));
  await assert.rejects(run("sleep", ["5"], { timeout: 50 }), (error) => !isMistake(error));
});
