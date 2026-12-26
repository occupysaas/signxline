import { mkdir, writeFile, copyFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { docker, run } from "./command.mjs";
import { required, USES } from "./results.mjs";

export function orderOf(scenario, prod) {
  if (scenario) return [USES[scenario], Number(scenario)].filter(Boolean);
  const first = [1, 2, 3, 4, 5, 6, 7, 8];
  return prod ? first : [...first, 10, 9, 11, 12, 13];
}

// Each server has its own envelopes. A dependent needs every part of its
// source cell to have passed, including any run on the previous server.
export async function runParts(cells, level, perform, progress) {
  const envelopes = new Map();
  for (const { cell, logs } of cells) {
    const number = cell.scenario;
    const sourceNumber = USES[number];
    const why = !perform ? "no runner" : sourceNumber && !envelopes.has(sourceNumber)
      ? `scenario ${sourceNumber} didn't pass` : "";
    for (const part of required(number)) {
      if ((part.level === "B-B") !== (level === "B-B")) continue;
      const name = [cell.language, number, part.part, part.level].filter(Boolean).join(" ");
      if (why) {
        Object.assign(cell, { result: "not_run", reason: why });
        progress(name + ": skipped");
        continue;
      }
      const done = await perform(number, part, envelopes);
      logs.push(done);
      cell.runs.push(done.entry);
      if (done.entry.result !== "pass") {
        cell.result = "fail";
        cell.reason ||= done.reason;
      }
      progress(name + ": " + done.entry.result);
    }
    if (cell.result !== "pass") envelopes.delete(number);
  }
}

const rows = text => text.toString().trim().split("\n").map(line => JSON.parse(line));

export function suiteTests(stdout, status) {
  let tests;
  try {
    tests = rows(stdout);
  } catch {
    throw new Error("suite gave no readable results (exit " + status + ")");
  }
  if (status !== 0 || tests.some(test => !test.name || test.result !== "pass")) {
    throw new Error("suite failed or skipped a test");
  }
  return tests.map(test => test.name);
}

const script = name => fileURLToPath(new URL("../../validators/" + name + ".sh", import.meta.url));

export async function prepareValidators() {
  for (const name of ["pyhanko", "dss", "verapdf"]) {
    try {
      await run(script("image"), [name], { timeout: 1_800_000 });
    } catch (error) {
      if (name !== "verapdf") throw error;
      console.warn("Could not prepare veraPDF:", error.message);
    }
  }
}

export async function validate(pdf, dir, level, log, execute = run) {
  const options = { check: false, timeout: 300_000, env: { ...process.env, VALIDATORS_OFFLINE: "1" } };
  const args = [pdf, "--trust", join(dir, "trust"), "--crl", join(dir, "crl"), "--level", level];

  let verapdf = "unavailable";
  try {
    const info = await execute(script("verapdf"), [pdf], options);
    log(info.stdout.toString());
    const [row] = rows(info.stdout);
    if (row.validator === "verapdf" && ["pass", "fail"].includes(row.verdict)) verapdf = row.verdict;
  } catch {
    log("No veraPDF verdict.");
  }
  let answer, validators;
  try {
    answer = await execute(script("validate"), args, options);
    log(answer.stdout.toString());
    if (answer.stderr) log(answer.stderr);
    validators = rows(answer.stdout);
  } catch (error) {
    throw Object.assign(error, { verapdf });
  }
  if (answer.status !== 0 || validators.length !== 2 || ["pyhanko", "dss"].some(name =>
    !validators.some(row => row.validator === name && row.verdict === "pass" && row.level === level))) {
    throw Object.assign(new Error("combined file failed validation at " + level), { verapdf });
  }
  return { validators, verapdf };
}

// Export from the server that actually sealed this file. Only public material
// belongs in the validator mounts, never the examples' trust folder.
export async function checkSeal(project, dir, api, envelopeId, level, log) {
  const folder = join(dir, "validation");
  const pdf = join(folder, "combined.pdf");
  const keys = what => docker(["exec", project + "-server-1", "signxline", "--config",
    "/etc/signxline/config.yaml", "keys", "export-" + what]);
  await mkdir(join(folder, "trust"), { recursive: true });
  await mkdir(join(folder, "crl"), { recursive: true });
  await writeFile(pdf, Buffer.from(await api.file("/envelopes/" + envelopeId + "/documents/combined"), "base64"));
  await writeFile(join(folder, "trust/seal.pem"), await keys("ca") + "\n");
  await writeFile(join(folder, "crl/seal.crl"), Buffer.from((await keys("crl")).split("-----")[2], "base64"));
  if (level === "B-T") {
    await copyFile(join(dir, "server/tsa.pem"), join(folder, "trust/tsa.pem"));
    await copyFile(join(dir, "tsa.crl"), join(folder, "crl/tsa.crl"));
  }
  return validate(pdf, folder, level, log);
}
