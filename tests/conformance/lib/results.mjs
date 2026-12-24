// What a run found, and what may be said about it (Plan 1.8 spec, sections 3.2
// and 4):
//
//   node results.mjs matrix <report.json> [<matrix.md>]
//
// The report is JSON, with the logs of its runs beside it:
//
//   {"pins": <parsePins>, "sources": [{"language", "commit", "added": [file]}],
//    "image": "sha256:…", "mode": "dev", "kind": "full|partial|weekly|stand_in",
//    "cells": [{"scenario", "language", "result": "pass|fail|not_run", "reason",
//      "runs": [{"part": "suite|driver", "level": "B-T|B-B|null",
//        "result": "pass|fail|not_run", "seconds", "tests": [name], "log": "logs/…txt"}]}]}
//
// `tests` names the tests of DocuSign's suite that ran and passed. One that was
// skipped or failed is not among them.
//
// Every cell is worked out again from its runs. A stored `result` can take a
// pass away, never give one. Whatever a report leaves in doubt is no pass.

import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";
import { LANGUAGES, parsePins } from "./pins.mjs";

const SCENARIOS = [
  "Embedded signing", "Signing via email", "Send binary documents", "List envelopes", "Envelope info",
  "Envelope recipients", "List envelope documents", "Download a document", "Envelope tab data", "Set tab values",
  "Access code", "Custom field data", "Delete and restore",
];
const NUMBERS = SCENARIOS.map((_, i) => i + 1);
// The scenario whose envelope each of these uses.
const USES = { 4: 1, 5: 1, 6: 2, 7: 2, 8: 2, 9: 10, 12: 10 };
// Those for which DocuSign has a test of its own, and those in which a browser
// signs, so that there is a sealed file of each level.
const SUITE = [1, 2, 10];
const SIGNED = [1, 2, 10, 11];
const NAMES = { node: "Node", python: "Python", java: "Java", csharp: "C#" };
const SHOWN = { pass: "pass", fail: "fail", not_run: "not run" };

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const MATRIX = here("../../../docs/compat/matrix.md");
const ownPins = () => parsePins(readFileSync(here("../pins.toml"), "utf8"));

// The runs that a cell needs, each once.
export function required(scenario) {
  if (!NUMBERS.includes(scenario)) {
    throw new Error(`no such scenario: ${scenario}`);
  }
  const levels = SIGNED.includes(scenario) ? ["B-T", "B-B"] : [null];
  const drivers = levels.map((level) => ({ part: "driver", level }));
  return SUITE.includes(scenario) ? [{ part: "suite", level: null }, ...drivers] : drivers;
}

// How much a run may claim. `named` is an image given by SIGNXLINE_IMAGE, which
// may be another program than this checkout.
export function kindOf({ languages, scenario, named, standIn, weekly }) {
  if (weekly || standIn) {
    return weekly ? "weekly" : "stand_in";
  }
  const all = LANGUAGES.every((language) => languages.includes(language));
  return all && !scenario && !named ? "full" : "partial";
}

// --- Cells

const list = (value) => (Array.isArray(value) ? value : []);
const cellsFor = (report, scenario, language) =>
  list(report.cells).filter((cell) => cell.scenario === scenario && cell.language === language);
const nameOf = ({ part, level }) => (level ? `${part} ${level}` : part);
const isLog = (path) => typeof path === "string" && /^logs\/\w[\w.-]*\.txt$/.test(path);

// Whether the examples of this language were those of the pins.
function sourceIsPinned(report, language, pins) {
  const [source, ...more] = list(report.sources).filter((entry) => entry.language === language);
  const { commit, added } = pins.sources[language];
  return more.length === 0 && source?.commit === commit && list(source.added).every((file) => added.includes(file));
}

// Why this run is no pass, or nothing.
function fault(run, scenario, language, pins) {
  if (run.result !== "pass") {
    return "didn't pass";
  }
  if (!isLog(run.log)) {
    return "has no log";
  }
  if (!(Number.isFinite(run.seconds) && run.seconds >= 0)) {
    return "has no time";
  }
  if (run.part === "suite") {
    const pinned = pins.sources[language].tests?.[scenario] ?? [];
    if (pinned.length === 0) {
      return "has no test that pins.toml names";
    }
    if (!Array.isArray(run.tests) || !isDeepStrictEqual([...run.tests].sort(), [...pinned].sort())) {
      return "didn't run exactly the pinned tests";
    }
  }
}

// `{result, reason}` for one cell. The reasons are fixed texts: they go into the
// matrix, where no path or time of a run may stand.
function judge(report, scenario, language, pins) {
  const answer = (result, reason = "") => ({ result, reason });
  const cells = cellsFor(report, scenario, language);
  if (cells.length > 1) {
    return answer("fail", "it is in the report twice");
  }
  // Stand-in envelopes take the place of the source scenarios. Such a report is
  // never compared with the matrix, and never reaches it.
  const source = report.kind === "stand_in" ? undefined : USES[scenario];
  if (source && judge(report, source, language, pins).result !== "pass") {
    return answer("not_run", `scenario ${source} didn't pass`);
  }
  if (cells.length === 0) {
    return answer("not_run", "it is not in the report");
  }
  const [cell] = cells;
  if (!sourceIsPinned(report, language, pins)) {
    return answer("fail", "the examples were not those of the pinned commit");
  }
  const runs = list(cell.runs);
  if (runs.every((run) => run.result === "not_run")) {
    return cell.result === "fail" ? answer("fail", "the report says that it failed") : answer("not_run", "nothing was run");
  }
  const needed = required(scenario);
  for (const need of needed) {
    const found = runs.filter((run) => run.part === need.part && run.level === need.level);
    if (found.length !== 1) {
      return answer("fail", `${nameOf(need)} is ${found.length === 0 ? "missing" : "there twice"}`);
    }
    const why = fault(found[0], scenario, language, pins);
    if (why) {
      return answer("fail", `${nameOf(need)} ${why}`);
    }
  }
  if (runs.length !== needed.length) {
    return answer("fail", "it has a run that the scenario doesn't have");
  }
  if (cell.result !== "pass") {
    return answer(cell.result === "not_run" ? "not_run" : "fail", "the report doesn't say that it passed");
  }
  return answer("pass");
}

// Each cell of the report's languages, worked out from its runs.
export function verdicts(report, pins = ownPins()) {
  return list(report.cells).map(({ scenario, language }) => ({
    scenario,
    language,
    ...judge(report, scenario, language, pins),
  }));
}

// What is wrong with the cells of these languages: each scenario once, no other.
function cellProblems(report, languages) {
  const problems = [];
  for (const language of languages) {
    for (const scenario of NUMBERS) {
      const { length } = cellsFor(report, scenario, language);
      if (length !== 1) {
        problems.push(`${scenario}, ${language}: ${length === 0 ? "not in the report" : "in the report twice"}`);
      }
    }
  }
  for (const { scenario, language } of list(report.cells)) {
    if (!NUMBERS.includes(scenario) || !LANGUAGES.includes(language)) {
      problems.push(`${scenario}, ${language}: there is no such cell`);
    }
  }
  return problems;
}

// Why this is not a full run of the pins.
function notFull(report, pins) {
  const problems = [];
  if (report.kind !== "full") {
    problems.push(`its kind is ${report.kind}`);
  }
  if (report.mode !== "dev") {
    problems.push(`its server ran in the mode ${report.mode}`);
  }
  // Podman gives the ID without the name of the hash.
  if (!/^(sha256:)?[0-9a-f]{64}$/.test(report.image)) {
    problems.push("it doesn't say which image was tested");
  }
  if (!isDeepStrictEqual(report.pins, pins)) {
    problems.push("its pins are not those of pins.toml");
  }
  for (const language of LANGUAGES.filter((language) => !sourceIsPinned(report, language, pins))) {
    problems.push(`the examples for ${language} were not those of the pinned commit`);
  }
  return [...problems, ...cellProblems(report, LANGUAGES)];
}

// --- The matrix

const BEGIN = "<!-- conformance:begin -->\n";
const END = "<!-- conformance:end -->";
const EMPTY = "No full run has been made";

// What the marked block of the matrix gets. Only a full run of the pins gives
// it, and the same report always the same.
export function toMatrix(report, pins = ownPins()) {
  const problems = notFull(report, pins);
  if (problems.length > 0) {
    throw new Error(`not a full run of the pins:\n  ${problems.join("\n  ")}`);
  }
  const all = NUMBERS.map((scenario) => LANGUAGES.map((language) => judge(report, scenario, language, pins)));
  const row = (cells) => `| ${cells.join(" | ")} |`;
  const commits = LANGUAGES.map((language) => `${NAMES[language]} \`${pins.sources[language].commit}\``);
  const reasons = all.flatMap((cells, i) =>
    cells.flatMap(({ result, reason }, j) =>
      result === "pass" ? [] : [`- ${i + 1}, ${NAMES[LANGUAGES[j]]}: ${SHOWN[result]}: ${reason}`],
    ),
  );
  return [
    `From a full run of the image \`sha256:${report.image.replace(/^sha256:/, "")}\`, in dev mode.`,
    `Examples at these commits: ${commits.join(", ")}.`,
    "",
    row(["#", "Scenario", ...LANGUAGES.map((language) => NAMES[language])]),
    "|---|----------|------|--------|------|----|",
    ...all.map((cells, i) => row([i + 1, SCENARIOS[i], ...cells.map(({ result }) => SHOWN[result])])),
    ...(reasons.length > 0 ? ["", ...reasons] : []),
    "",
  ].join("\n");
}

// The text before the block, the block, and the text after it.
function parts(text) {
  const [before, rest, ...more] = text.split(BEGIN);
  const [block, after, ...ends] = rest?.split(END) ?? [];
  if (after === undefined || more.length > 0 || ends.length > 0 || before.includes(END)) {
    throw new Error("matrix.md needs one marked block for the conformance results");
  }
  return [before, block, after];
}

// The text of the matrix with `block` in the marked place.
export function intoMatrix(text, block) {
  const [before, , after] = parts(text);
  return `${before}${BEGIN}${block}${END}${after}`;
}

// What the matrix says, by "<scenario>, <language>". Empty before the first full run.
function table(text) {
  const [, block] = parts(text);
  const said = new Map();
  if (block.startsWith(EMPTY)) {
    return said;
  }
  for (const line of block.split("\n")) {
    const [, number, ...cells] = line.split("|").map((part) => part.trim()).slice(0, -1);
    if (NUMBERS.includes(Number(number)) && cells.length === LANGUAGES.length + 1) {
      cells.slice(1).forEach((shown, i) => {
        if (Object.values(SHOWN).includes(shown)) {
          said.set(`${number}, ${LANGUAGES[i]}`, shown);
        }
      });
    }
  }
  if (said.size !== NUMBERS.length * LANGUAGES.length) {
    throw new Error("the table of the conformance results in matrix.md can't be read");
  }
  return said;
}

// Holds a report against the matrix. `release` needs a full run in which all 52
// passed; `languages` compares only the cells of those. `problems` is empty if
// all is well; `compared` counts the cells that the matrix says something about,
// which is none before the first full run.
export function check(report, { release, languages, matrix = readFileSync(MATRIX, "utf8"), pins = ownPins() }) {
  if (!release && !languages?.length) {
    throw new Error("check needs release or languages");
  }
  const unknown = list(languages).find((language) => !LANGUAGES.includes(language));
  if (unknown) {
    throw new Error(`no such language: ${unknown}`);
  }
  const wanted = release ? LANGUAGES : languages;
  const problems = release ? notFull(report, pins) : cellProblems(report, wanted);
  if (!release && !["full", "partial"].includes(report.kind)) {
    problems.push(`a ${report.kind} report isn't compared with the matrix`);
  }
  if (!release && report.mode !== "dev") {
    problems.push(`a report of the mode ${report.mode} isn't compared with the matrix`);
  }
  const said = table(matrix);
  if (release && said.size === 0) {
    problems.push("the matrix holds no full run yet");
  }
  let compared = 0;
  for (const scenario of NUMBERS) {
    for (const language of wanted) {
      const { result, reason } = judge(report, scenario, language, pins);
      const key = `${scenario}, ${language}`;
      if (release && result !== "pass") {
        problems.push(`${key}: ${SHOWN[result]}: ${reason}`);
      }
      if (said.has(key)) {
        compared++;
        if (said.get(key) !== SHOWN[result]) {
          problems.push(`${key}: the matrix says ${said.get(key)}, this run says ${SHOWN[result]}`);
        }
      }
    }
  }
  return { problems, compared };
}

// --- What is kept

const GONE = "[removed]";
// What a token is written with, also URL-encoded.
const CHAR = String.raw`(?:[A-Za-z0-9_.~+/=-]|%[0-9A-Fa-f]{0,2})`;
// A token that was broken over lines goes on in the next one: with 8 or more such
// characters, a letter and a digit among them, whatever follows, or with others
// if nothing follows. A date at the start of a line is no part of it.
const BREAK = String.raw`(?:\r?\n|\\r\\n|\\n)[ \t]*`;
const DIGIT = String.raw`(?=[A-Za-z_.~+/=%-]*[0-9])`;
const LAST = String.raw`(?=[ \t]*(?:$|[\r\n"'<>,;)&}\]]|\\[rn"]))`;
const LETTER = String.raw`(?=[0-9_.~+/=%-]*[A-Za-z])`;
const MORE =
  String.raw`(?:${BREAK}(?!\d{4}-\d\d)` +
  `(?:(?=${CHAR}{8})${DIGIT}${LETTER}${CHAR}+|(?:(?=${CHAR}{16})|${DIGIT})${CHAR}+${LAST}))*`;
const VALUE = `${CHAR}+${MORE}`;
const SLASH = String.raw`(?:/|\\/|%2F|%252F)`;
const SPACE = String.raw`(?:\s|\+|%20|\\n)`;
// A name can follow an encoded character, such as %22.
const START = String.raw`(?:(?<![A-Za-z])|(?<=%[0-9A-F]{2}))`;
const QUOTE = String.raw`(?:\\*["']|%22)`;
const SECRET =
  "(?:access(?:[ _+-]|%20)?code|access_?token|refresh_?token|id_?token|client_?secret|code_?verifier|assertion)";

const long = (value, at) => value.replace(/\\[rn]|\s/g, "").length >= at;

// Each rule has what stays in its first group and what goes in its last. A third
// function says whether it is a secret at all.
const RULES = [
  // Signing and download links.
  [`(${SLASH}(?:s|signing${SLASH}(?:view|d))${SLASH}(?:${BREAK}(?=${CHAR}{16}))?)(${VALUE})`],
  [String.raw`(Cookie["']?\s*[:=]\s*)([^\r\n]+)`],
  [String.raw`(Authorization${QUOTE}?\s*[:=]\s*${QUOTE}?(?:Bearer|Basic)${SPACE}+)(${VALUE})`],
  // Without its header, "Bearer" is also a word of ordinary text.
  [`(Bearer${SPACE}+)(${VALUE})`, (value) => long(value, 8) && /[^a-z.]/.test(value)],
  // Codes and tokens by their names, in quotes and without.
  [String.raw`(${START}${SECRET}${QUOTE}?\s*(?:=>?|:|%3D|%3A|%253D)\s*(\\*["']))((?:(?!\2)(?:\\.|[^\r\n\\]))+${MORE})`],
  [String.raw`(${START}${SECRET}(?:%22)?(?:=|%3D|%3A|%253D)%22)((?:(?!%22)[^\s&"'])+)`],
  [String.raw`(${START}${SECRET}${QUOTE}?\s*(?:=>?|:|%3D|%3A|%253D)\s*)(?!%22)([^\s"'&,;{}()\[\]<>\\]+${MORE})`],
  [String.raw`(\\*["'](?:link_?)?token\\*["']\s*:\s*\\*["'])(${VALUE})`, (value) => long(value, 16)],
  // Authorization codes, and the access code as the signing app sends it. "code"
  // is also the name of an error's code.
  [`((?:[?&]|&amp;|%3F|%26)code(?:=|%3D))(${VALUE})`],
  [`((?<![A-Za-z0-9_])code=)(${VALUE})`, (value) => long(value, 16)],
  [
    String.raw`(\\*["'](?:authorization_?)?code\\*["']\s*:\s*(\\*["']))((?:(?!\2)(?:\\.|[^\r\n\\]))+${MORE})`,
    // Such as ECONNREFUSED or ERR_MODULE_NOT_FOUND.
    (value) => !/^(E[A-Z]+|[A-Z]+(_[A-Z0-9]+)+)$/.test(value),
  ],
  // JWTs, wherever they stand. They begin with `{"` in base64.
  [
    String.raw`((?:(?<![A-Za-z0-9_-])|(?<=%[0-9A-F]{2})))(eyJ${CHAR}*${MORE})`,
    (value) => /\.|%2E/i.test(value) || long(value, 30),
  ],
].map(([pattern, secret = () => true]) => ({ pattern: new RegExp(pattern, "gi"), secret }));

// The text without signing and download links, tokens, and access and
// authorization codes.
export function redact(text) {
  return RULES.reduce(
    (all, { pattern, secret }) =>
      all.replace(pattern, (match, ...found) => {
        const groups = found.slice(0, -2);
        const value = groups.at(-1);
        return secret(value) ? match.slice(0, match.length - value.length) + GONE : match;
      }),
    String(text),
  );
}

// Writes a log of the report in `folder`. Nothing is written before `redact`.
export function writeLog(folder, path, text) {
  if (!isLog(path)) {
    throw new Error(`not the path of a log: ${path}`);
  }
  mkdirSync(join(folder, "logs"), { recursive: true });
  writeFileSync(join(folder, path), redact(text));
}

export function writeReport(folder, report) {
  const clean = (_, value) => (typeof value === "string" ? redact(value) : value);
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, "report.json"), `${JSON.stringify(report, clean, 2)}\n`);
}

// What is wrong with the logs beside a report.
export function checkLogs(report, folder) {
  return list(report.cells).flatMap((cell) =>
    list(cell.runs).flatMap(({ log }) => {
      if (!isLog(log)) {
        return [`${cell.scenario}, ${cell.language}: a run has no log`];
      }
      if (!existsSync(join(folder, log))) {
        return [`${log}: no such log`];
      }
      const text = readFileSync(join(folder, log), "utf8");
      return redact(text) === text ? [] : [`${log}: is not redacted`];
    }),
  );
}

function main([command, file, target = MATRIX, ...rest]) {
  if (command !== "matrix" || !file || rest.length > 0) {
    throw new Error("usage: node results.mjs matrix <report.json> [<matrix.md>]");
  }
  const report = JSON.parse(readFileSync(file, "utf8"));
  const problems = checkLogs(report, dirname(resolve(file)));
  if (problems.length > 0) {
    throw new Error(problems.join("\n"));
  }
  writeFileSync(target, intoMatrix(readFileSync(target, "utf8"), toMatrix(report)));
  console.log("The table is written.");
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
