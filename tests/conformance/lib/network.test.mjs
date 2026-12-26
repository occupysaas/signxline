import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { serve } from "./command.mjs";
import { docker, dockerInFront, folder, runnerImage, signxlineImage } from "./fixture.mjs";
import { checkNetworks, probe, probeAgainst } from "./network.mjs";

const podman = /podman/i.test(docker("--version"));
const ISOLATED = podman ? [] : ["-o", "com.docker.network.bridge.gateway_mode_ipv4=isolated"];

// A run made by hand: networks `<project>_examples` (closed) and
// `<project>_normal`, and a way to add containers.
function project(t, options = ISOLATED) {
  const name = `signxline-conformance-test-${randomBytes(4).toString("hex")}`;
  const label = ["--label", `com.docker.compose.project=${name}`];
  const made = { containers: [], networks: [] };
  t.after(() => {
    for (const container of made.containers.reverse()) {
      docker("rm", "-f", "-v", container);
    }
    for (const network of made.networks) {
      docker("network", "rm", network);
    }
  });
  const network = (short, ...args) => {
    docker("network", "create", ...label, ...args, `${name}_${short}`);
    made.networks.push(`${name}_${short}`);
  };
  network("examples", "--internal", ...options);
  network("normal");
  const container = (service, ...args) => {
    const full = `${name}-${service}-1`;
    docker(
      "run", "-d", "--name", full, ...label, "--label", `com.docker.compose.service=${service}`,
      "--stop-signal", "KILL", ...args,
    );
    made.containers.push(full);
    return full;
  };
  // `listen` stands in for signxline: something that accepts connections on 443.
  const listen = ["-e", 'require("net").createServer((s) => s.end()).listen(443, "0.0.0.0")'];
  const server = () =>
    container(
      "server", "--network", `${name}_examples`, "--network-alias", "account-d.docusign.com",
      "--network-alias", "demo.docusign.net", "--network-alias", "sign.example.test",
      "--sysctl", "net.ipv4.ip_unprivileged_port_start=443",
      runnerImage(), "node", ...listen,
    );
  const idle = (service, ...args) => container(service, ...args, runnerImage(), "sleep", "300");
  return { name, network, container, server, idle };
}

test("containers on the run's internal networks pass", async (t) => {
  const run = project(t);
  run.idle("node", "--network", `${run.name}_examples`);
  run.idle("setup", "--network", "none");
  assert.deepEqual(await checkNetworks(run.name), { ok: true, open: [], services: ["node", "setup"] });
});

test("each container with another network or a port is found", async (t) => {
  const run = project(t);
  const closed = ["--network", `${run.name}_examples`];
  run.idle("good", ...closed);
  const two = run.idle("two", ...closed);
  docker("network", "connect", `${run.name}_normal`, two);
  const open = [
    two,
    run.idle("host", "--network", "host"),
    run.idle("default"),
    run.idle("shared", "--network", `container:${two}`),
    run.idle("port", ...closed, "-p", "127.0.0.1::80"),
  ];
  // An internal network, but not one of this run.
  const other = project(t);
  open.push(run.idle("other", "--network", `${other.name}_examples`));
  run.network("six", "--internal", "--ipv6", ...ISOLATED);
  open.push(run.idle("six", "--network", `${run.name}_six`));
  if (!podman) {
    run.network("gateway", "--internal");
    open.push(run.idle("gateway", "--network", `${run.name}_gateway`));
  }
  const result = await checkNetworks(run.name);
  assert.equal(result.ok, false);
  assert.deepEqual(result.open, open.sort());
});

test("a container that has ended counts too", async (t) => {
  const run = project(t);
  run.idle("good", "--network", `${run.name}_examples`);
  const ended = run.container("ended", "--network", `${run.name}_normal`, runnerImage(), "true");
  docker("wait", ended);
  const result = await checkNetworks(run.name);
  assert.deepEqual([result.open, result.services], [[ended], ["good"]]);
});

test("an error or an empty answer of the engine is no result", async (t) => {
  await assert.rejects(checkNetworks("signxline-conformance-none"), /lists no container/);
  const answers = {
    "an error": 'case "$1" in ps) echo a ;; *) exit 1 ;; esac',
    "an error of the list": "exit 1",
    nothing: 'case "$1" in ps) echo a ;; esac',
    "an empty list": 'case "$1" in ps) echo a ;; *) echo "[]" ;; esac',
    "one of two": 'case "$1" in ps) echo a; echo b ;; *) echo "[{}]" ;; esac',
    "no settings": 'case "$1" in ps) echo a ;; *) echo "[{}]" ;; esac',
  };
  const path = process.env.PATH;
  for (const [what, script] of Object.entries(answers)) {
    process.env.PATH = dockerInFront(folder(t), script);
    try {
      await assert.rejects(checkNetworks("x"), undefined, what);
    } finally {
      process.env.PATH = path;
    }
  }
  // A network about which the engine says nothing is an open one.
  const silent = `case "$1 $2" in
    "ps "*) echo a ;;
    "--version "*) echo "Docker version 29" ;;
    "container "*) echo '[{"Name":"/a","Config":{"Labels":{}},"State":{},"HostConfig":{"NetworkMode":"n"},
      "NetworkSettings":{"Networks":{"n":{"NetworkID":"1"}}}}]' ;;
    *) echo "[{}]" ;;
  esac`;
  process.env.PATH = dockerInFront(folder(t), silent);
  try {
    assert.deepEqual((await checkNetworks("x")).open, ["a"]);
  } finally {
    process.env.PATH = path;
  }
});

test("the probe finds a container that has a way out", async (t) => {
  const run = project(t);
  run.server();
  run.idle("node", "--network", `${run.name}_examples`);
  assert.deepEqual(await probe(run.name, signxlineImage()), { ok: true, open: [] });
  const two = run.idle("two", "--network", `${run.name}_examples`);
  docker("network", "connect", `${run.name}_normal`, two);
  assert.deepEqual(await probe(run.name, signxlineImage()), { ok: false, open: [two] });
  for (const list of [["ps", "-a"], ["network", "ls"]]) {
    assert.equal(docker(...list, "-q", "--filter", `label=org.signxline.conformance=${run.name}`), "");
  }
});

// What Docker before 28 does with every internal network: it takes the option
// `isolated`, shows it, and ignores it. The gateway is then an address of the host.
test("the probe finds a gateway that leads to the host", async (t) => {
  const control = `signxline-conformance-test-control-${randomBytes(4).toString("hex")}`;
  t.after(() => docker("rm", "-f", control));
  const normal = `${project(t).name}_normal`;
  const run = project(t, []);
  const all = [run.server(), run.idle("node", "--network", `${run.name}_examples`)].sort();
  if (!podman) {
    assert.deepEqual(await probe(run.name, signxlineImage()), { ok: false, open: all });
  }
  // The same with the parts, as Podman keeps such a gateway apart from the host.
  // There, its place takes the part of the host.
  docker("run", "-d", "--name", control, "--network", normal, "--stop-signal", "KILL", runnerImage(), "sleep", "300");
  const place = podman ? ["podman", "unshare", "--rootless-netns"] : [];
  const script = fileURLToPath(new URL("listener.mjs", import.meta.url));
  const [program, ...args] = [...place, process.execPath, script];
  const listener = await serve(program, args);
  t.after(() => listener.stop());
  const { port, addresses } = JSON.parse(listener.line);
  const host = addresses.map((address) => ({ address, port }));
  assert.deepEqual(await probeAgainst(run.name, [host], control), { ok: false, open: all });
});

test("the probe finds a wrong address of DocuSign's names", async (t) => {
  const run = project(t);
  run.server();
  const wrong = run.idle(
    "node", "--network", `${run.name}_examples`, "--add-host", "demo.docusign.net:192.0.2.1",
  );
  assert.deepEqual(await probe(run.name, signxlineImage()), { ok: false, open: [wrong] });
});

test("the probe is an error if it can't show anything", async (t) => {
  const run = project(t);
  const node = run.idle("node", "--network", `${run.name}_examples`);
  await assert.rejects(probe(run.name, signxlineImage()), /signxline doesn't run/);
  run.server();
  // Nobody listens there, so the server outside can't be reached by anybody.
  const nobody = [{ address: "192.0.2.1", port: 9 }];
  const free = project(t).idle("control", "--network", "none");
  await assert.rejects(probeAgainst(run.name, [nobody], free), /can't be reached by a container that has a way out.*no address on this machine.*firewall on this machine, or an older Podman/s);
  // A container in which the question itself fails.
  docker("exec", node, "rm", "/usr/bin/timeout");
  await assert.rejects(probe(run.name, signxlineImage()), /can't reach signxline on port 443/);
  docker("exec", node, "rm", "/bin/bash");
  await assert.rejects(probe(run.name, signxlineImage()), /bash/);
});
