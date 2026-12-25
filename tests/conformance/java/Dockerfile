# Where DocuSign's Java examples run. `run.mjs` gives the pinned commit as
# `source`, and packages.lock for the rest. The examples themselves are not in
# the image: they are mounted at /source once they are checked, and /harness is
# this folder. build.sh compiles them into /build.
FROM docker.io/library/maven:3.10.0-eclipse-temurin-17-resolute@sha256:bec7efd9938efefcf02de53581a19f6816fb6066169a8ea45f52763222ffeb48
WORKDIR /deps
COPY --from=source pom.xml ./
COPY packages.lock lock/checksums.sha256
# Maven refuses a file without the right hash, and asks again after a minute
# without an answer, not after half an hour.
ENV MAVEN_ARGS="--batch-mode --no-transfer-progress -Dmaven.repo.local=/deps/repository \
	-Daether.trustedChecksumsSource.summaryFile=true \
	-Daether.trustedChecksumsSource.summaryFile.basedir=/deps/lock \
	-Daether.trustedChecksumsSource.summaryFile.originAware=false \
	-Daether.artifactResolver.postProcessor.trustedChecksums=true \
	-Daether.artifactResolver.postProcessor.trustedChecksums.checksumAlgorithms=SHA-256 \
	-Daether.artifactResolver.postProcessor.trustedChecksums.failIfMissing=true \
	-Daether.transport.http.requestTimeout=60000"
# Compiles nothing. It writes down where the packages are, in Maven's own order,
# which matters: some hold parts of others. The project's tests come without a
# program that runs them. The second package is one (D-0001).
RUN mvn dependency:build-classpath -Dmdep.outputFile=/deps/classpath \
	&& mvn dependency:copy -Dartifact=org.junit.platform:junit-platform-console-standalone:1.8.2 \
		-Dmdep.stripVersion=true -DoutputDirectory=/deps
# build.sh writes these options.
RUN printf '#!/bin/sh\nexec java @/build/options Driver "$@"\n' > /usr/local/bin/driver \
	&& printf '#!/bin/sh\nexec bash /harness/suite.sh "$@"\n' > /usr/local/bin/suite \
	&& chmod 0755 /usr/local/bin/driver /usr/local/bin/suite
