# Signing page

This Vue 3 app opens from an invitation or an embedded recipient view.
It uses the signing API on the same host. See the
[server settings](../../README.md#operations-notes) for `signing` and `email`.
Keep invitation and view URLs private.

## Build and test

Use Node.js 22.19 or later and npm. From the repository root, run
`make signing-ui` to install the locked packages and build into
`apps/signing-ui/dist`. Build the server after the page so it embeds
the new files.

- `make signing-ui-lint` checks types.
- `make signing-ui-test` runs Vitest and the Node tests.
- `make signing-ui-size` checks the size of the built page.
- `make signing-ui-deny` checks package licences.

For browser tests, install Playwright's browsers after building the page.

```sh
(cd apps/signing-ui && node_modules/.bin/playwright install --with-deps)
make signing-ui-e2e
```

This checks the size, builds the server and runs Chromium, Firefox and
WebKit at two screen sizes. Use `make signing-ui-e2e BROWSER=chromium`
to run just Chromium. The optional `make signing-ui-speed` measures a
sample page.
