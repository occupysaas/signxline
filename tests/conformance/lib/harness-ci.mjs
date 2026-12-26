// Each long file gets a machine. Everything else runs together.
import { LANGUAGES } from "./pins.mjs";

export function matrix(files) {
  const quick = [];
  const jobs = [];
  for (const file of files) {
    if (!/^[\w.-]+\.test\.mjs$/.test(file)) throw new Error("Unexpected test filename: " + file);
    const name = file.slice(0, -".test.mjs".length);
    if (LANGUAGES.includes(name)) {
      jobs.push({ name, language: name, files: [file] });
    } else if (name === "network" || name === "run" || name.startsWith("run-")) {
      jobs.push({ name, server: true, files: [file] });
    } else {
      quick.push(file);
    }
  }
  jobs.push({ name: "quick", files: quick });
  return jobs;
}

if (import.meta.main) console.log(JSON.stringify(matrix(process.argv.slice(2))));
