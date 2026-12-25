# Where DocuSign's Node examples run. `run.mjs` gives the pinned commit as
# `source`, and an empty folder for the rest. The examples themselves are not in
# the image: they are mounted at /source once they are checked, and /harness is
# this folder. Node finds the packages in /node_modules from any place.
FROM docker.io/library/node:26-slim@sha256:0266f6c9d930c7e62881a56f737231ea23fc02b0e96703da0784a09032f71389
WORKDIR /deps
COPY --from=source package.json package-lock.json .npmrc ./
COPY --from=source shims ./shims
RUN npm ci --ignore-scripts --no-audit --no-fund && mv node_modules /
# One package is a folder of the repository. So it comes from the checked source.
RUN rm -r shims && ln -s /source/shims /shims
RUN printf '#!/bin/sh\nexec node /harness/driver.js "$@"\n' > /usr/local/bin/driver \
	&& printf '#!/bin/sh\nexec bash /harness/suite.sh "$@"\n' > /usr/local/bin/suite \
	&& chmod 0755 /usr/local/bin/driver /usr/local/bin/suite
# The authority of the run's own certificate (D-0001).
ENV NODE_EXTRA_CA_CERTS=/trust/ca.crt
