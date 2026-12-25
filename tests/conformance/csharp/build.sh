#!/usr/bin/env bash
set -euo pipefail

cp /trust/ca.crt /usr/local/share/ca-certificates/signxline.crt
update-ca-certificates

# Keep even the launcher's intermediate files off the read-only source.
project=/harness/Driver/Driver.csproj
options=(-p:Configuration=Release -p:ArtifactsPath=/build/artifacts)
dotnet restore "$project" "${options[@]}" --source /deps -p:NuGetAudit=false
dotnet build "$project" "${options[@]}" --no-restore -o /build/out

# TestConfig looks four levels up from the test process.
mkdir -p /build/suite/bin/Release/net8.0
ln -s /source/launcher-csharp /build/launcher-csharp
