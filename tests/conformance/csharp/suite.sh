#!/usr/bin/env bash
set -euo pipefail

case "${1:-}" in
  1) name=EmbeddedSigningCeremony_CorrectInputParameters_ReturnsEnvelopeIdAndRedirectUrl ;;
  2) name=SigningViaEmail_CorrectInputParameters_ReturnEnvelopeId ;;
  10) name=SetEnvelopeTabValue_CorrectInputParameters_ReturnsEnvelopeIdAndRedirectURL ;;
  *) echo "no suite for scenario ${1:-}" >&2; exit 2 ;;
esac

# TestConfig reads these for the SDK's JWT grant.
app() { sed -n "s/.*\"$1\":\"\([^\"]*\)\".*/\1/p" /trust/app.json; }
CLIENT_ID="$(app integrationKey)"
IMPERSONATED_USER_ID="$(app user)"
PRIVATE_KEY="$(cat /trust/app.key)"
export CLIENT_ID IMPERSONATED_USER_ID PRIVATE_KEY
export SIGNER_EMAIL=signer@example.test SIGNER_NAME='Conformance Signer'

cd /build/suite/bin/Release/net8.0
exec dotnet /build/out/Driver.dll suite "$name"
