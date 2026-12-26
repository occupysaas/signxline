// Online preparation only. Review the licences before committing packages.lock.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parsePins } from "../lib/pins.mjs";
import { fetchSource } from "../lib/source.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const source = resolve(process.env.CONFORMANCE_CACHE || resolve(here, "../.cache"), "sources/csharp");
const read = (name) => readFileSync(resolve(here, name), "utf8");
const { repository, commit } = parsePins(read("../pins.toml")).sources.csharp;
await fetchSource(source, repository, commit);
const image = read("Dockerfile").match(/^FROM (\S+@sha256:[a-f0-9]{64})$/m)[1];
const list = execFileSync("docker", [
  "run", "--rm", "--security-opt", "label=disable", "-v", `${source}:/source:ro`, "-v", `${here}:/harness:ro`,
  "-e", "DOTNET_CLI_TELEMETRY_OPTOUT=1", "-e", "DOTNET_NOLOGO=1", image, "bash", "-ec", `
    cp -r /harness/Lock /lock
    dotnet build /lock -o /tool >&2
    dotnet restore /harness/Driver/Driver.csproj -p:Configuration=Release -p:ArtifactsPath=/build/artifacts \
      --packages /packages --source https://api.nuget.org/v3/index.json >&2
    dotnet /tool/Lock.dll
  `,
], { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });
const lines = list.trimEnd().split("\n");
for (const line of lines) {
  if (!/^[a-f0-9]{64}  [a-z0-9_.-]+ \S+ https:\/\/api\.nuget\.org\/v3-flatcontainer\/\S+ .+$/.test(line)) {
    throw new Error(`Unexpected package line: ${line}`);
  }
}
writeFileSync(resolve(here, "packages.lock"), list);
console.log(`Review the licences of ${lines.length} packages in csharp/packages.lock`);
