// Says which program a checkout of signxline holds, so that a run can tell
// whether its image is of that program.

import { createHash } from "node:crypto";
import { lstat, readFile, readlink } from "node:fs/promises";
import { join } from "node:path";
import { git } from "./source.mjs";

// `{commit, changed, content}`: the commit, whether files that go into the image
// differ from it, and a hash of all these files. Only `content` decides what is
// the same program: two changed trees can differ, and a commit may change
// nothing but texts. .dockerignore says what goes into the image. Files that Git
// ignores count, as Docker takes them too.
export async function readCheckout(root) {
  const files = [":(literal)Dockerfile", ":(literal).dockerignore"];
  for (const line of (await readFile(join(root, ".dockerignore"), "utf8")).split("\n")) {
    if (line.startsWith("!")) {
      files.push(`:(literal)${line.slice(1)}`);
    } else if (line !== "" && line !== "*" && !line.startsWith("#")) {
      files.push(`:(exclude,glob)${line}`, `:(exclude,glob)${line}/**`);
    }
  }
  const ask = async (...args) => (await git(root, ["--no-optional-locks", ...args])).stdout.toString();
  const commit = (await ask("rev-parse", "--verify", "HEAD")).trim();
  const changed = (await ask("status", "--porcelain", "--ignored", "--", ...files)) !== "";
  const paths = (await ask("ls-files", "-z", "--cached", "--others", "--", ...files)).split("\0").filter(Boolean);
  if (paths.length === 0) {
    throw new Error(`${root} has no file for the image`);
  }
  const all = createHash("sha256");
  for (const path of [...new Set(paths)].sort()) {
    let found;
    try {
      found = await lstat(join(root, path));
    } catch (error) {
      if (error.code === "ENOENT") {
        continue; // Deleted, but still in the index.
      }
      throw error;
    }
    const link = found.isSymbolicLink();
    const content = link ? await readlink(join(root, path)) : await readFile(join(root, path));
    const kind = link ? "link" : found.mode & 0o111 ? "program" : "file";
    all.update(JSON.stringify([path, kind, createHash("sha256").update(content).digest("hex")]));
  }
  return { commit, changed, content: all.digest("hex") };
}
