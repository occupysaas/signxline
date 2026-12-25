# Where DocuSign's Python examples run. `run.mjs` gives the pinned commit as
# `source`, and packages.lock for the rest. The examples themselves are not in
# the image: they are mounted at /source once they are checked, and /harness is
# this folder.
FROM docker.io/library/python:3.12-slim@sha256:df5f432ededef71dda688441d1e57f631b2427541ac6cce5cf65da41745d3f76
WORKDIR /deps
COPY --from=source requirements.txt ./
COPY packages.lock ./
# One package has only its source, and setuptools builds it. pip would fetch
# another one for that, without a hash. The last line fails if the examples need
# what isn't there.
RUN export PIP_NO_CACHE_DIR=1 PIP_ROOT_USER_ACTION=ignore PIP_DISABLE_PIP_VERSION_CHECK=1 \
	&& grep -A 1 '^setuptools==' packages.lock > setuptools.lock \
	&& pip install --require-hashes --no-deps -r setuptools.lock \
	&& pip install --require-hashes --no-deps --no-build-isolation -r packages.lock \
	&& pip install --no-index -r requirements.txt && pip check
# The SDK trusts the list of certifi and no setting (D-0001). So each start
# writes that list with the authority of the run's own certificate at its end.
RUN bundle="$(python -c 'import certifi; print(certifi.where())')" && cp "$bundle" authorities.pem \
	&& printf '#!/bin/sh\nset -e\ncat /deps/authorities.pem /trust/ca.crt > "%s"\nexec "$@"\n' "$bundle" > /usr/local/bin/trusting \
	&& printf '#!/bin/sh\nexec trusting python /harness/driver.py "$@"\n' > /usr/local/bin/driver \
	&& printf '#!/bin/sh\nexec trusting bash /harness/suite.sh "$@"\n' > /usr/local/bin/suite \
	&& chmod 0755 /usr/local/bin/trusting /usr/local/bin/driver /usr/local/bin/suite
# /source can't be written.
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1
