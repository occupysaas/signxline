// Proves that no container of a run has a way out, before any example runs.
//
// `checkNetworks` reads back what the container engine says about each
// container. `probe` then tries it out. Neither guesses: an error, an empty
// answer or one of another form ends the run.

import { fileURLToPath } from "node:url";
import { docker, isPodman, run, serve } from "./command.mjs";

// The names in the examples' source. They lead to signxline, inside a run only (D-0001).
export const HOSTS = ["account-d.docusign.com", "demo.docusign.net"];

// On whatever the harness starts without Compose, with the run's name as the value.
export const LABEL = "org.signxline.conformance";
const COMPOSE_LABEL = "com.docker.compose.project";

const LIMIT = { timeout: 20_000 };

async function inspect(kind, names) {
  const answer = JSON.parse(await docker([kind, "inspect", ...names], LIMIT));
  if (!Array.isArray(answer) || answer.length !== names.length) {
    throw new Error(`docker ${kind} inspect: ${answer?.length} answers to ${names.length} questions`);
  }
  return answer;
}

// The containers of the run, also those that have ended.
async function containers(project) {
  const list = await docker(["ps", "-a", "-q", "--no-trunc", "--filter", `label=${COMPOSE_LABEL}=${project}`], LIMIT);
  if (list === "") {
    throw new Error(`docker lists no container of ${project}`);
  }
  return (await inspect("container", list.split("\n"))).map((container) => ({
    name: container.Name.replace(/^\//, ""),
    service: container.Config.Labels["com.docker.compose.service"],
    running: container.State.Running === true,
    mode: container.HostConfig.NetworkMode,
    ports: Object.keys(container.HostConfig.PortBindings ?? {}),
    networks: container.NetworkSettings.Networks ?? {},
  }));
}

// Whether the network belongs to the run and has no way out. Podman and Docker
// spell the same settings differently.
async function closed(id, project) {
  const [network] = await inspect("network", [id]);
  const labels = network.Labels ?? network.labels ?? {};
  // An internal network still has an address of the host, unless Docker is told
  // otherwise. Podman has no such setting. Without root that address belongs to
  // a place of its own, where the host's services aren't. With root a container
  // could reach them, so `run.mjs` refuses such a Podman.
  const isolated =
    (await isPodman()) || network.Options?.["com.docker.network.bridge.gateway_mode_ipv4"] === "isolated";
  return (
    (network.Internal ?? network.internal) === true &&
    (network.EnableIPv6 ?? network.ipv6_enabled) === false &&
    labels[COMPOSE_LABEL] === project &&
    isolated
  );
}

// `open` names each container of the run that has another network than the
// run's internal ones, or a port on the host. `services` are those that run.
export async function checkNetworks(project) {
  const known = new Map();
  const isClosed = async (id) => {
    if (!known.has(id)) {
      known.set(id, await closed(id, project));
    }
    return known.get(id);
  };
  const open = [];
  const services = [];
  for (const { name, service, running, mode, ports, networks } of await containers(project)) {
    const names = Object.keys(networks);
    let ok = ports.length === 0;
    if (mode === "none") {
      ok &&= names.every((network) => network === "none");
    } else {
      // "host", or the network of another container.
      ok &&= typeof mode === "string" && mode !== "host" && !mode.includes(":") && names.length > 0;
      for (const network of ok ? names : []) {
        ok &&= await isClosed(networks[network].NetworkID || network);
      }
    }
    if (!ok) {
      open.push(name);
    }
    if (running) {
      services.push(service);
    }
  }
  return { ok: open.length === 0, open: open.sort(), services: services.sort() };
}

// Tries to connect to signxline's port 443 ($1) and to the address and port outside
// ($2, $3), and looks up the names after them. It needs only bash and what
// Debian and Ubuntu always have, so it runs in every image of a run.
const QUESTIONS = `
can() { timeout 5 bash -c 'exec 3<>"/dev/tcp/$0/$1"' "$1" "$2" 2>/dev/null && echo yes || echo no; }
echo "inside $(can "$1" 443)"
echo "outside $(can "$2" "$3")"
for name in "\${@:4}"; do echo "$name $(getent ahosts "$name" | cut -d' ' -f1 | sort -u | tr '\\n' ' ')"; done
echo end`;

async function ask(container, server, outside, names) {
  const args = ["exec", container, "bash", "-c", QUESTIONS, "probe", server, outside.address, outside.port, ...names];
  const lines = (await docker(args, { timeout: 30_000 })).split("\n").map((line) => line.trim());
  if (lines.length !== names.length + 3 || lines.at(-1) !== "end") {
    throw new Error(`${container}: no clear answer: ${lines.join(" / ")}`);
  }
  return new Map(lines.slice(0, -1).map((line) => [line.split(" ")[0], line.split(" ").slice(1).join(" ")]));
}

// Asks every running container of the run whether it reaches a server outside.
// `control` is a container that does have a way out. If that one can't reach
// it, the others' failure would say nothing, and this is an error. Each must
// also reach signxline in the same way, which shows that the way works there.
export async function probeAgainst(project, outside, control) {
  const all = (await containers(project)).filter((container) => container.running && container.mode !== "none");
  const server = all.find((container) => container.service === "server");
  if (!server) {
    throw new Error("signxline doesn't run");
  }
  if ((await ask(control, "127.0.0.1", outside, [])).get("outside") !== "yes") {
    throw new Error("the server outside can't be reached by a container that has a way out, so nothing is shown");
  }
  const open = [];
  for (const { name, networks } of all) {
    const shared = Object.keys(networks).find((network) => server.networks[network]);
    if (!shared) {
      throw new Error(`${name} is on no network with signxline`);
    }
    const address = server.networks[shared].IPAddress;
    // Only the examples' network has the names.
    const names = shared === `${project}_examples` ? HOSTS : [];
    const answer = await ask(name, address, outside, names);
    if (answer.get("inside") !== "yes") {
      throw new Error(`${name} can't reach signxline on port 443, so nothing is shown`);
    }
    if (answer.get("outside") !== "no" || names.some((host) => answer.get(host) !== address)) {
      open.push(name);
    }
  }
  return { ok: open.length === 0, open: open.sort() };
}

// The reachability check of the spec, section 3.1. The server outside is this
// program, on the address that the host has in a normal network. Whatever has a
// way out reaches it, and nobody but this machine does. A container there
// wouldn't do: Docker keeps normal networks apart from each other too, so
// a runner with a way out might not reach it either. `image` is any with
// bash and sleep.
export async function probe(project, image) {
  const outside = `${project}-outside`;
  const control = `${project}-control`;
  let listener;
  try {
    for (const name of [outside, control]) {
      await docker(["network", "create", "--label", `${LABEL}=${project}`, name], LIMIT);
      // Podman makes the network only with its first container.
      const options = ["--name", name, "--network", name, "--label", `${LABEL}=${project}`, "--stop-signal", "KILL"];
      await docker(["run", "-d", "--pull", "never", ...options, "--entrypoint", "sleep", image, "300"], LIMIT);
    }
    const [{ NetworkSettings }] = await inspect("container", [outside]);
    const address = NetworkSettings.Networks[outside].Gateway;
    // The host side of Podman's containers is a place of its own.
    const place = (await isPodman()) ? ["podman", "unshare", "--rootless-netns"] : [];
    const script = fileURLToPath(new URL("listener.mjs", import.meta.url));
    const [program, ...args] = [...place, process.execPath, script, address];
    listener = await serve(program, args);
    return await probeAgainst(project, { address, port: listener.line }, control);
  } finally {
    listener?.stop();
    // An error here must not hide the one before it. The clean-up of the run
    // removes what is still there, and tells if it can't.
    for (const name of [outside, control]) {
      await run("docker", ["rm", "-f", "-v", name], { check: false }).catch(() => {});
      await run("docker", ["network", "rm", name], { check: false }).catch(() => {});
    }
  }
}
