FROM docker.io/library/node:26-slim@sha256:0266f6c9d930c7e62881a56f737231ea23fc02b0e96703da0784a09032f71389
WORKDIR /browser
ENV PLAYWRIGHT_BROWSERS_PATH=/browser/browsers HOME=/home/signer
COPY package.json package-lock.json ./
# The exact Chromium headless shell revision is in playwright-core/browsers.json.
RUN groupadd -g 10001 signer && useradd -m -u 10001 -g signer signer \
    && npm ci --ignore-scripts --no-audit --no-fund \
    && node -e 'const shell = require("./node_modules/playwright-core/browsers.json").browsers.find(b => b.name === "chromium-headless-shell"); if (shell.revision !== "1260" || shell.browserVersion !== "161.0.8219.4") process.exit(1)' \
    && node node_modules/playwright-core/cli.js install --with-deps --only-shell chromium \
    && apt-get update && apt-get install -y --no-install-recommends libnss3-tools openssl \
    && rm -rf /var/lib/apt/lists/*
USER 10001:10001
