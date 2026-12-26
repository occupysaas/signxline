#!/usr/bin/env bash
# Compiles DocuSign's Java examples and their tests from /source into /build, and
# what calls them from this folder. The settings are those of pom.xml and of its
# parent. Maven itself isn't used: it would write beside the source.
set -euo pipefail

resources=/source/src/main/resources
packages="$(cat /deps/classpath)"
lombok="$(tr : '\n' <<<"$packages" | grep '/lombok-[^/]*\.jar$')"

# compile <to> <class path> <from>, all in one go.
compile() {
  local to="$1" path="$2" from="$3"
  mkdir "$to"
  find "$from" -name '*.java' -print0 | sort -z |
    xargs -0 -x -n 10000 javac -nowarn -Xlint:-options -encoding UTF-8 -source 11 -target 11 -parameters \
      -processorpath "$lombok" -cp "$path" -d "$to"
}
compile /build/main "$packages" /source/src/main/java
compile /build/tests "/build/main:$packages" /source/src/test/java
compile /build/driver "/build/main:$packages:/deps/junit-platform-console-standalone.jar" /harness

# Java trusts this run's authority and no other (D-0001). There is nothing to
# hide in the file, but it can't be made without a password.
keytool -importcert -noprompt -alias signxline -file /trust/ca.crt \
  -keystore /build/trust.p12 -storetype PKCS12 -storepass changeit
cat > /build/options <<OPTIONS
-Duser.home=/build
-Djavax.net.ssl.trustStore=/build/trust.p12
-Djavax.net.ssl.trustStorePassword=changeit
-Djavax.net.ssl.trustStoreType=PKCS12
-cp /build/driver:/build/main:$resources:$packages
OPTIONS
