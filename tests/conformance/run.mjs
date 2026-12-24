#!/usr/bin/env node
// Runs DocuSign's own example programs, unchanged, against signxline, cut off
// from the internet (Plan 1.8 spec, sections 3 to 5):
//
//   node run.mjs prepare [--lang <language>]
//   node run.mjs run [--lang <language>] [--scenario <1 to 13>]
//
// `prepare` needs the internet and gets no secret. `run` has both the other way
// round. The Makefile has a target for each. Works with Docker and with Podman
// as `docker`, on Linux.
//
// Environment: SIGNXLINE_IMAGE, an image to test instead of one built from this
// checkout; CONFORMANCE_CACHE, the folder for what `prepare` fetches (.cache
// here).
//
// Exit status: 0 if every cell that was asked for passed, 1 if one failed or the
// run was stopped by a check, 2 if it could not start, 3 if nothing was tested.

import { generateKeyPairSync, randomBytes, randomUUID } from "node:crypto";
import { existsSync } from "node:fs";
import { chmod, copyFile, cp, mkdir, mkdtemp, readdir, readFile, rename, rm, writeFile } from "node:fs/promises";
import { constants, tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { docker, isPodman, keepRunning, resume, run, stopAll } from "./lib/command.mjs";
import { checkNetworks, HOSTS, LABEL, probe } from "./lib/network.mjs";
import { LANGUAGES, parsePins } from "./lib/pins.mjs";
import { checkSource, fetchSource } from "./lib/source.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const root = join(here, "../..");
const cache = process.env.CONFORMANCE_CACHE || join(here, ".cache");
const preparedFile = join(cache, "prepared.json");
const sourceOf = (language) => join(cache, "sources", language);
// A language takes part once it has an image to run its examples in.
const hasRunner = (language) => existsSync(join(here, language, "Dockerfile"));

// What the person must do before a run can start.
class CannotStart extends Error {}
// What a check found.
class Failed extends Error {}

const readPins = async () => parsePins(await readFile(join(here, "pins.toml"), "utf8"));

async function readPrepared() {
  try {
    return { runners: {}, ...JSON.parse(await readFile(preparedFile, "utf8")) };
  } catch {
    return { runners: {} };
  }
}

// The ID of an image on this machine, or null. A name can get another image
// at any time, by a second checkout for example; an ID can't.
async function imageId(name) {
  const { status, stdout } = await run("docker", ["image", "inspect", "-f", "{{.Id}}", name], {
    check: false,
    timeout: 5000,
  });
  return status === 0 ? stdout.toString().trim() : null;
}

async function needDocker() {
  try {
    await docker(["ps", "-q"], { timeout: 5000 });
  } catch (error) {
    throw new CannotStart(`Docker, or Podman as \`docker\`, is needed: ${error.message}`);
  }
}

// --- Prepare

async function build(name, context, args = []) {
  const folder = await mkdtemp(join(tmpdir(), "signxline-conformance-"));
  try {
    const idFile = join(folder, "id");
    // Podman's own image format has no health check. Docker ignores this.
    const env = { ...process.env, BUILDAH_FORMAT: "docker" };
    await run("docker", ["build", "-t", name, "--iidfile", idFile, ...args, context], { env, timeout: 3_600_000 });
    return (await readFile(idFile, "utf8")).trim();
  } finally {
    await rm(folder, { recursive: true, force: true });
  }
}

async function prepare(languages) {
  const pins = await readPins();
  await needDocker();
  for (const language of languages) {
    const { repository, commit } = pins.sources[language];
    console.log(`${language}: ${repository} ${commit}: ${await fetchSource(sourceOf(language), repository, commit)}`);
  }
  const prepared = await readPrepared();
  if (process.env.SIGNXLINE_IMAGE) {
    console.log("server: SIGNXLINE_IMAGE is set, so no image is built");
  } else {
    console.log("server: building the image from this checkout, which can take a while");
    prepared.server = await build("signxline-conformance-server", root);
  }
  if (!(await imageId(pins.images.gotenberg))) {
    console.log("gotenberg: fetching the image");
    await run("docker", ["pull", pins.images.gotenberg], { timeout: 1_800_000 });
  }
  for (const language of languages.filter(hasRunner)) {
    console.log(`${language}: building the image with its dependencies`);
    const source = ["--build-context", `source=${sourceOf(language)}`];
    prepared.runners[language] = await build(`signxline-conformance-${language}`, join(here, language), source);
  }
  await writeFile(`${preparedFile}.${process.pid}`, JSON.stringify(prepared, null, 2));
  await rename(`${preparedFile}.${process.pid}`, preparedFile);
  console.log("Prepared.");
  return 0;
}

// --- Run

// The images by ID, once everything a run needs is there. This only looks at
// this machine, so it can't hang on a slow network.
async function findImages(languages, pins) {
  await needDocker();
  const prepared = await readPrepared();
  const missing = [];
  const find = async (what, name) => {
    const id = name && (await imageId(name));
    if (!id) {
      missing.push(`the image ${what}`);
    }
    return id;
  };
  const images = {
    server: await find("of signxline", process.env.SIGNXLINE_IMAGE || prepared.server),
    gotenberg: await find("of Gotenberg", pins.images.gotenberg),
    runners: {},
  };
  for (const language of languages) {
    if (!existsSync(sourceOf(language))) {
      missing.push(`the source for ${language}`);
    }
    if (hasRunner(language)) {
      images.runners[language] = await find(`for ${language}`, prepared.runners[language]);
    }
  }
  if (missing.length > 0) {
    const one = languages.length === 1 ? ` LANG=${languages[0]}` : "";
    throw new CannotStart(`Missing: ${missing.join(", ")}. Run this first:\n\n  make conformance-prepare${one}\n`);
  }
  return images;
}

// Copies the source for this run and checks it, before and after, against the
// pinned commit. A runner starts only for a language that this returned. A copy,
// because a run adds its own settings, and because nobody else changes it
// afterwards.
async function checkedCopy(language, { commit, added }, dir) {
  const source = sourceOf(language);
  const refuse = ({ ok, unexpected }) => {
    if (!ok) {
      const list = unexpected.slice(0, 20).join("\n  ");
      const more = unexpected.length > 20 ? `\n  and ${unexpected.length - 20} more` : "";
      throw new Failed(
        `${language}: the source in ${source} is not commit ${commit}. Changed, added or missing:\n  ${list}${more}`,
      );
    }
  };
  // Settings that lie there already are somebody's own.
  refuse(await checkSource(source, commit, []));
  const copy = join(dir, "sources", language);
  const filter = (path) => path !== join(source, ".git");
  await cp(source, copy, { recursive: true, verbatimSymlinks: true, filter });
  refuse(await checkSource(copy, commit, added, source));
  console.log(`${language}: the source is commit ${commit}, unchanged`);
  return { language, commit, added };
}

// The run's own certificate, keys and accounts. `server` is for signxline alone,
// `trust` for the examples. The authority's key stays in the container that made
// it and is gone with it.
async function makeSecrets(project, image, dir) {
  const server = join(dir, "server");
  const trust = join(dir, "trust");
  await mkdir(server);
  await mkdir(trust);
  const names = HOSTS.map((host) => `--name ${host}`).join(" ");
  const { stdout } = await run("docker", [
    "run", "--rm", "--pull", "never", "--name", `${project}-keys`, "--label", `${LABEL}=${project}`,
    "--network", "none", "--read-only", "--cap-drop", "ALL", "--security-opt", "no-new-privileges",
    "--tmpfs", "/tmp:mode=1777", "--entrypoint", "sh", image, "-ec",
    `signxline dev certs --out /tmp/keys ${names} >&2
    signxline keys generate-master > /tmp/keys/master_key
    tar -cf - -C /tmp/keys ca.crt tls.crt tls.key master_key`,
  ]);
  await run("tar", ["-xf", "-", "--no-same-owner", "-C", server], { input: stdout });
  await rename(join(server, "ca.crt"), join(trust, "ca.crt"));

  // In the form in which DocuSign gives out such keys, which all SDKs read.
  const app = generateKeyPairSync("rsa", {
    modulusLength: 2048,
    publicKeyEncoding: { type: "spki", format: "pem" },
    privateKeyEncoding: { type: "pkcs1", format: "pem" },
  });
  const [account, user, key] = [randomUUID(), randomUUID(), randomUUID()];
  const scopes = ["signature", "impersonation"];
  // JSON is YAML too.
  const seed = {
    accounts: [{ id: account, name: "Conformance" }],
    users: [{ id: user, email: "sender@example.test", name: "Conformance Sender" }],
    memberships: [{ user, account, default: true, role: "admin" }],
    integration_keys: [
      { id: key, account, name: "Conformance", scopes, rsa_keys: [{ kid: randomUUID(), pem: app.publicKey }] },
    ],
    consents: [{ user, key, scopes }],
  };
  await writeFile(join(server, "seed.json"), JSON.stringify(seed));
  await copyFile(join(here, "server.yaml"), join(server, "config.yaml"));
  await writeFile(join(trust, "app.key"), app.privateKey);
  await writeFile(join(trust, "app.json"), JSON.stringify({ account, user, integrationKey: key }));
  // The containers' users are others than the one who runs this. The folder
  // above is closed to everybody else on this machine.
  for (const folder of [server, trust]) {
    for (const file of await readdir(folder)) {
      await chmod(join(folder, file), 0o644);
    }
  }
}

// Podman's own service, for Compose, which can't use Podman without one.
async function podmanSocket(dir) {
  const socket = join(dir, "podman.sock");
  const stop = keepRunning("podman", ["system", "service", "--time", "0", `unix://${socket}`]);
  for (let i = 0; i < 100 && !existsSync(socket); i++) {
    await sleep(100);
  }
  return { host: `unix://${socket}`, stop };
}

function composeArgs(project, podman, profiles) {
  const files = ["compose.yaml", ...(podman ? ["compose.podman.yaml"] : [])];
  return [
    "compose", "--env-file", "/dev/null", "-p", project,
    ...files.flatMap((file) => ["-f", join(here, file)]),
    ...profiles.flatMap((profile) => ["--profile", profile]),
  ];
}

// Removes everything that has the run's name, whoever made it. `docker compose
// down` isn't enough: a run can be stopped while Compose is still creating
// things.
async function sweep(project) {
  const kinds = [
    ["container", ["ps", "-a", "-q"], ["rm", "-f", "-v"]],
    ["network", ["network", "ls", "-q"], ["network", "rm"]],
    ["volume", ["volume", "ls", "-q"], ["volume", "rm"]],
  ];
  const labels = [`com.docker.compose.project=${project}`, `${LABEL}=${project}`];
  let left;
  for (let round = 0; round < 10; round++) {
    left = [];
    for (const [kind, list, remove] of kinds) {
      for (const label of labels) {
        const ids = (await docker([...list, "--filter", `label=${label}`])).split("\n").filter(Boolean);
        if (ids.length > 0) {
          left.push(...ids.map((id) => `${kind} ${id}`));
          if (kind === "container") {
            // At once. Podman would first wait for each to end by itself.
            await run("docker", ["kill", ...ids], { check: false });
          }
          await run("docker", [...remove, ...ids], { check: false });
        }
      }
    }
    if (left.length === 0) {
      return;
    }
    await sleep(200);
  }
  throw new Error(`could not remove ${left.join(", ")}`);
}

async function runScenarios(languages, scenario) {
  if (process.platform !== "linux") {
    throw new CannotStart("A run needs Linux: it proves the isolation with an address of the containers' host.");
  }
  const pins = await readPins();
  const images = await findImages(languages, pins);
  const project = `signxline-conformance-${randomBytes(6).toString("hex")}`;
  // Only its owner can enter it.
  const dir = await mkdtemp(join(tmpdir(), `${project}-`));
  let service;
  try {
    console.log(`run ${project}, signxline ${images.server}`);
    const sources = [];
    for (const language of languages) {
      sources.push(await checkedCopy(language, pins.sources[language], dir));
    }
    await makeSecrets(project, images.server, dir);

    const runners = sources.map(({ language }) => language).filter((language) => images.runners[language]);
    const podman = await isPodman();
    const env = { ...process.env, RUN_DIR: dir, RUN_SERVER_IMAGE: images.server, RUN_GOTENBERG_IMAGE: images.gotenberg };
    for (const language of runners) {
      env[`RUN_${language.toUpperCase()}_IMAGE`] = images.runners[language];
    }
    if (podman) {
      service = await podmanSocket(dir);
      env.DOCKER_HOST = service.host;
    }
    const services = ["gotenberg", "server", ...runners].sort();
    const up = ["up", "-d", "--wait", "--wait-timeout", "120", ...services];
    await run("docker", [...composeArgs(project, podman, runners), ...up], { env, timeout: 180_000 });

    // From here on foreign code could run. Nothing does before both checks pass.
    const networks = await checkNetworks(project);
    if (!networks.ok) {
      throw new Failed(`These containers have a network or a port that they must not have: ${networks.open.join(", ")}`);
    }
    if (networks.services.join() !== services.join()) {
      throw new Failed(`Not every container was checked: running are ${networks.services.join(", ")}`);
    }
    const reach = await probe(project, images.server);
    if (!reach.ok) {
      throw new Failed(`These containers have a way out, or a wrong address for signxline: ${reach.open.join(", ")}`);
    }
    console.log(`isolation: checked for ${services.join(", ")}`);

    for (const language of runners) {
      // Compiles /source into /build, for the languages that need it.
      if (existsSync(join(here, language, "build.sh"))) {
        await run("docker", ["exec", `${project}-${language}-1`, "bash", "/harness/build.sh"], { timeout: 600_000 });
        console.log(`${language}: built`);
      }
    }

    // The scenarios of the spec's section 4 start here, one after the other.
    const asked = scenario ? `scenario ${scenario}` : "the scenarios";
    console.error(`NOT A RESULT: ${asked} for ${languages.join(", ")} can't be run yet, so nothing was tested.`);
    return 3;
  } finally {
    await cleanUp(project, dir, service);
  }
}

// --- Stopping

let signalled = null;
let cleaning = false;

async function cleanUp(project, dir, service) {
  cleaning = true;
  resume();
  try {
    await sweep(project);
    // It may still have been busy with what it was asked before.
    service?.stop();
    await sweep(project);
  } finally {
    service?.stop();
    await rm(dir, { recursive: true, force: true });
  }
}

for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) {
  process.on(signal, () => {
    if (!signalled && !cleaning) {
      signalled = signal;
      console.error("Stopping, and removing what this run made.");
      stopAll("stopped");
    }
  });
}
// If whoever reads the output has gone, the run still has to clean up.
for (const stream of [process.stdout, process.stderr]) {
  stream.on("error", () => {});
}

function parse(args) {
  const { values, positionals } = parseArgs({
    args,
    options: { lang: { type: "string" }, scenario: { type: "string" } },
    allowPositionals: true,
  });
  const [command, ...rest] = positionals;
  if (!["prepare", "run"].includes(command) || rest.length > 0 || (command === "prepare" && values.scenario)) {
    throw new Error("usage: node run.mjs prepare|run [--lang <language>] [--scenario <number>]");
  }
  if (values.lang !== undefined && !LANGUAGES.includes(values.lang)) {
    throw new Error(`no such language: ${values.lang}. There are ${LANGUAGES.join(", ")}`);
  }
  if (values.scenario !== undefined && !/^([1-9]|1[0-3])$/.test(values.scenario)) {
    throw new Error(`no such scenario: ${values.scenario}. They are numbered 1 to 13`);
  }
  return { command, languages: values.lang ? [values.lang] : LANGUAGES, scenario: values.scenario };
}

// Files are for the containers' users too, whatever the umask is.
process.umask(0o022);
// Settings of the person's own Compose projects.
for (const name of Object.keys(process.env)) {
  if (name.startsWith("COMPOSE_")) {
    delete process.env[name];
  }
}

try {
  let what;
  try {
    what = parse(process.argv.slice(2));
  } catch (error) {
    throw new CannotStart(error.message);
  }
  if (what.command === "prepare") {
    process.exitCode = await prepare(what.languages);
  } else {
    // Podman would pass a proxy on to the containers, which must have none.
    for (const name of Object.keys(process.env)) {
      if (/^(https?|ftp|all|no)_proxy$/i.test(name)) {
        delete process.env[name];
      }
    }
    process.exitCode = await runScenarios(what.languages, what.scenario);
  }
} catch (error) {
  if (!signalled) {
    console.error(error instanceof Failed ? `FAILED  ${error.message}` : error.message);
  }
  process.exitCode = error instanceof CannotStart ? 2 : 1;
}
if (signalled) {
  process.exitCode = 128 + constants.signals[signalled];
}
