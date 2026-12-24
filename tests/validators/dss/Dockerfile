# EU DSS (LGPL-2.1) for validate.sh. A test tool only: this image is never
# published or shipped. The libraries and their SHA-256 are in jars.lock, which
# comes from pom.xml (see the end of this file).
FROM docker.io/library/eclipse-temurin:25.0.5.1_2-jdk-noble@sha256:4b8048a40721206a8880e8cd3a6a699fb3d94be4afb5c8ff587bbd8b303149a1 AS build
WORKDIR /app
COPY jars.lock Fetch.java ./
RUN mkdir jars && java Fetch.java jars.lock jars
# The policy is DSS's own default, unchanged, from its library.
COPY Validate.java policy.sha256 ./
RUN jar xf jars/dss-policy-jaxb-6.5.2.jar policy/constraint.xml && sha256sum -c policy.sha256
RUN javac -Xlint:all -Werror -cp 'jars/*' Validate.java

FROM docker.io/library/eclipse-temurin:25.0.5.1_2-jre-noble@sha256:e1f573688f5faf6da5726c0edc3a52bfd8b160f512532ba3aa5a37a79d5c9ffb
WORKDIR /app
COPY --from=build /app/jars jars
COPY --from=build /app/Validate.class ./
COPY --from=build /app/policy/constraint.xml policy.xml
ENTRYPOINT ["java", "-Dslf4j.internal.verbosity=ERROR", "-Duser.language=en", "-cp", "/app:/app/jars/*", "Validate"]

# To update: change the version in pom.xml, then with Maven
#   mvn dependency:copy-dependencies -Dmdep.useRepositoryLayout=true -DoutputDirectory=jars
# and write "<sha256>  <path below jars/>" of each jar to jars.lock, sorted by path.
# Read what changed in policy/constraint.xml of the new dss-policy-jaxb, then
# write its SHA-256 to policy.sha256.
