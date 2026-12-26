# Local test image only. Never publish it or export its cache (CLEAN_ROOM.md).
FROM mcr.microsoft.com/dotnet/sdk:8.0.428-bookworm-slim@sha256:1b955f179b02df4f0eb5fadedaa898cbe44d620a64aab52eec72c8e91d1355b5
ENV DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 NUGET_PACKAGES=/build/packages
WORKDIR /deps
COPY packages.lock ./
RUN set -eu; while read -r hash name version url licence; do \
      file="$name.$version.nupkg"; \
      test "$url" = "https://api.nuget.org/v3-flatcontainer/$name/$version/$file"; \
      test -n "$licence"; \
      curl -fsS --retry 3 "$url" -o "$file"; \
      echo "$hash  $file" | sha256sum -c -; \
    done < packages.lock; test -s packages.lock
RUN printf '#!/bin/sh\nexec dotnet /build/out/Driver.dll driver "$@"\n' > /usr/local/bin/driver \
    && printf '#!/bin/sh\nexec bash /harness/suite.sh "$@"\n' > /usr/local/bin/suite \
    && chmod 0755 /usr/local/bin/driver /usr/local/bin/suite
