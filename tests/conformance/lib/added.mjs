// The files that the harness puts beside an example's source, because the
// example takes its settings from there and from nowhere else. pins.toml lists
// them. None holds more than this run's own key.

import { chmod, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

const MAKERS = {
  "app/private.key": (_, trust) => readFile(join(trust, "app.key")),
  // The app can't be imported without it. The sample, as the repository has it,
  // is enough: nothing that is run here reads an account from it.
  "app/ds_config.py": (source) => readFile(join(source, "app/ds_config_sample.py")),
};

// Writes the files in `added` into `source`, the copy of a run. `trust` holds
// the run's key. A file that is there already is an error.
export async function addSettings(source, added, trust) {
  for (const file of added) {
    if (!Object.hasOwn(MAKERS, file)) {
      throw new Error(`pins.toml lists ${file}, which nothing here makes`);
    }
    await writeFile(join(source, file), await MAKERS[file](source, trust), { flag: "wx", mode: 0o644 });
    await chmod(join(source, file), 0o644);
  }
}
