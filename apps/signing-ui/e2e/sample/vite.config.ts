import { mergeConfig } from "vite";

import app from "../../vite.config.ts";

// The page that is measured: the app's shell and settings, with a page of a document
// and 50 fields. It is never part of the server.
export default mergeConfig(app, {
  root: import.meta.dirname,
  build: { outDir: "../../dist-sample", emptyOutDir: true },
});
