// Collects the licence texts of everything that is in the server's program.
//
//   node scripts/notices.mjs <folder>
//
// Writes into the folder what comes with each archive and image of a release:
// THIRD-PARTY.txt for the Rust packages, and RUST-STANDARD-LIBRARY.html for
// Rust's standard library. It uses the functions of the desktop app's list
// (apps/desktop/release/notices.mjs).
//
// Needs cargo-about and the downloaded crates (`cargo fetch --locked`). Exit code
// 0, or 1 with one line per problem, and then there is neither file.

import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

import { attempt, isMain, report } from "../apps/desktop/release/lib/cli.mjs";
import {
  checkText, makeNotices, readRustVersion, readStandardLibrary, readText, run, runCargoAbout, rustPackages,
} from "../apps/desktop/release/notices.mjs";

const REPOSITORY = fileURLToPath(new URL("../", import.meta.url));
const SERVER = join(REPOSITORY, "apps/signxline");
const COPIED = fileURLToPath(new URL("licence-texts/", import.meta.url));

// The texts in `licence-texts`, for crates that come without one, and texts about
// code of others that isn't in the program. Both as in the desktop app's list.
const COPIED_TEXTS = [
  {
    crates: ["alloc-stdlib"],
    file: "alloc-stdlib.txt",
    source:
      "https://github.com/dropbox/rust-alloc-no-stdlib/blob/0a81fd6928ea3b33c8cd484aa4575d50ffb98012/LICENSE",
  },
];
const LEFT_OUT = [];

const introduce = (rustVersion) => `Licences of the signxline server

signxline is licensed under the Apache License, Version 2.0. That is
the first text below.

The program contains the packages that are named below, each above its
licence texts and notices. A text that several packages share is there
once.

The source code of each package is public, at this address with the
name and the version from below:
https://crates.io/crates/<name>/<version>

The program also contains the standard library of Rust ${rustVersion}.
Its notices are in the file RUST-STANDARD-LIBRARY.html beside this one.
`;

// What cargo-about found, without the crates of this repository: signxline's own
// licence covers them.
export function withoutOwn({ crates, licenses }) {
  const isOwn = ({ name, source }) => !source && /^signxline(-|$)/.test(name);
  return {
    crates: crates.filter(({ package: crate }) => !isOwn(crate)),
    licenses: licenses.map((licence) => ({
      ...licence,
      used_by: licence.used_by.filter(({ crate }) => !isOwn(crate)),
    })),
  };
}

// The names of the contract are in the program. NOTICE has their licence, which the
// contract begins with, as comments.
export function checkContractNotice(notice, contract) {
  const words = (text) => text.split(/\s+/).filter(Boolean).join(" ");
  const lines = contract.split(/\r?\n/);
  const end = lines.findIndex((line) => !line.startsWith("#"));
  const licence = words(lines.slice(0, end).map((line) => line.slice(1)).join("\n"));
  if (licence === "") {
    throw new Error("api/esignature.yaml begins with no licence");
  }
  if (!words(notice).includes(licence)) {
    throw new Error("NOTICE doesn't have the licence that api/esignature.yaml begins with");
  }
}

function main(args) {
  if (args.length !== 1 || args[0].startsWith("-")) {
    console.error("usage: node scripts/notices.mjs <folder>");
    return 1;
  }
  const [notices, standard] = ["THIRD-PARTY.txt", "RUST-STANDARD-LIBRARY.html"].map((name) => join(args[0], name));
  rmSync(notices, { force: true });
  rmSync(standard, { force: true });
  const problems = [];
  const rustc = (...how) => run(process.env.RUSTC || "rustc", how, REPOSITORY);
  const packages = attempt(problems, "cargo about", () => {
    const table = { table: COPIED_TEXTS, folder: COPIED, leftOut: LEFT_OUT };
    return rustPackages(problems, withoutOwn(runCargoAbout(SERVER)), table);
  });
  const rustVersion = attempt(problems, "rustc", () => readRustVersion(rustc("--version")));
  const library = attempt(problems, "Rust's standard library", () =>
    readStandardLibrary(rustc("--print", "sysroot").replace(/\r?\n$/, "")),
  );
  const licence = attempt(problems, "signxline", () => {
    const text = readText(REPOSITORY, "LICENSE");
    checkText(text);
    return text;
  });
  attempt(problems, "the contract", () =>
    checkContractNotice(readText(REPOSITORY, "NOTICE"), readText(REPOSITORY, "api/esignature.yaml")),
  );
  if (problems.length === 0) {
    mkdirSync(args[0], { recursive: true });
    writeFileSync(notices, makeNotices({ licence, rustVersion, packages, introduction: introduce(rustVersion) }));
    writeFileSync(standard, library);
    console.log(`licence texts written: ${packages.length} crates`);
  }
  return report(problems);
}

if (isMain(import.meta.url)) {
  process.exitCode = main(process.argv.slice(2));
}
