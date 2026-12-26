// Fetches an example repository and proves that nobody changed it.
//
// The files are compared with the objects of the pinned commit. Git's index,
// its settings and .gitignore are never asked: `git status` believes them, and
// they can be changed. Each object is hashed here, from the commit down to each
// file, so the commit's ID in pins.toml vouches for every byte.

import { createHash } from "node:crypto";
import { chmod, lstat, mkdir, mkdtemp, readdir, readFile, readlink, rename, rm, symlink, writeFile } from "node:fs/promises";
import { basename, dirname, join } from "node:path";
import { run } from "./command.mjs";

const FILE = "100644";
const PROGRAM = "100755";
const LINK = "120000";
const FOLDER = "40000";
const MODULE = "160000";

// Git without the settings, hooks, credentials and questions of whoever runs this.
export function git(dir, args, options) {
  const env = Object.fromEntries(Object.entries(process.env).filter(([name]) => !name.startsWith("GIT_")));
  Object.assign(env, {
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_NO_LAZY_FETCH: "1",
    GIT_NO_REPLACE_OBJECTS: "1",
    GIT_TERMINAL_PROMPT: "0",
  });
  return run("git", ["-C", dir, ...args], { env, ...options });
}

const hash = (type, content) => createHash("sha1").update(`${type} ${content.length}\0`).update(content).digest("hex");

// The contents of these objects, by ID.
async function objects(repository, type, ids) {
  const found = new Map();
  const wanted = [...new Set(ids)];
  if (wanted.length === 0) {
    return found;
  }
  const { stdout } = await git(repository, ["cat-file", "--batch"], { input: `${wanted.join("\n")}\n` });
  let at = 0;
  for (const id of wanted) {
    const end = stdout.indexOf("\n", at);
    const head = stdout.subarray(at, end).toString().split(" ");
    if (end < 0 || head[0] !== id || head[1] !== type) {
      throw new Error(`${repository} has no ${type} ${id}`);
    }
    const content = stdout.subarray(end + 1, end + 1 + Number(head[2]));
    if (hash(type, content) !== id) {
      throw new Error(`${repository}: the ${type} ${id} is not what its ID says`);
    }
    found.set(id, content);
    at = end + 1 + content.length + 1;
  }
  return found;
}

// Everything in the commit except its folders: path → {mode, id}.
async function entries(repository, commit) {
  if (!/^[0-9a-f]{40}$/.test(commit)) {
    throw new Error(`not a commit ID: ${commit}`);
  }
  const text = (await objects(repository, "commit", [commit])).get(commit).toString();
  const all = new Map();
  let folders = [{ path: "", id: text.match(/^tree ([0-9a-f]{40})\n/)[1] }];
  while (folders.length > 0) {
    const trees = await objects(repository, "tree", folders.map((folder) => folder.id));
    const next = [];
    for (const folder of folders) {
      const tree = trees.get(folder.id);
      for (let at = 0; at < tree.length; ) {
        const space = tree.indexOf(" ", at);
        const zero = tree.indexOf(0, space);
        const mode = tree.subarray(at, space).toString();
        const path = folder.path + tree.subarray(space + 1, zero).toString();
        const id = tree.subarray(zero + 1, zero + 21).toString("hex");
        at = zero + 21;
        if (mode === FOLDER) {
          next.push({ path: `${path}/`, id });
        } else if ([FILE, PROGRAM, LINK, MODULE].includes(mode)) {
          all.set(path, { mode, id });
        } else {
          throw new Error(`${path}: the commit gives it the unknown mode ${mode}`);
        }
      }
    }
    folders = next;
  }
  return all;
}

// Compares the folder with the commit. `unexpected` names each file that is
// changed, missing or added, sorted. The files in `allowed` may be added, but
// may not differ from one that the commit has. Of a folder that isn't in the
// commit, only the folder is named. `repository` is where the commit is, if
// `dir` is a copy without it.
export async function checkSource(dir, commit, allowed, repository = dir) {
  const missing = await entries(repository, commit);
  const folders = new Set();
  const addFolders = (path) => {
    for (let at = path.indexOf("/"); at > 0; at = path.indexOf("/", at + 1)) {
      folders.add(path.slice(0, at));
    }
  };
  for (const [path, { mode }] of missing) {
    addFolders(path);
    if (mode === MODULE) {
      // Git leaves an empty folder there. The commit says nothing about what
      // would be in it, so nothing may be.
      folders.add(path);
      missing.delete(path);
    }
  }
  allowed.forEach(addFolders);

  const unexpected = [];
  const visit = async (folder) => {
    for (const name of await readdir(join(dir, folder))) {
      const path = folder + name;
      if (path === ".git" && repository === dir) {
        continue;
      }
      const found = await lstat(join(dir, path));
      if (found.isDirectory()) {
        if (folders.has(path)) {
          await visit(`${path}/`);
        } else {
          unexpected.push(`${path}/`);
        }
        continue;
      }
      const wanted = missing.get(path);
      if (!wanted) {
        if (!allowed.includes(path) || !found.isFile()) {
          unexpected.push(path);
        }
        continue;
      }
      missing.delete(path);
      let mode = null;
      let content = null;
      if (found.isFile()) {
        mode = found.mode & 0o100 ? PROGRAM : FILE;
        content = await readFile(join(dir, path));
      } else if (found.isSymbolicLink()) {
        mode = LINK;
        content = await readlink(join(dir, path), "buffer");
      }
      if (mode !== wanted.mode || hash("blob", content) !== wanted.id) {
        unexpected.push(path);
      }
    }
  };
  await visit("");
  unexpected.push(...missing.keys());
  unexpected.sort();
  return { ok: unexpected.length === 0, unexpected };
}

const NETWORK = new RegExp(["Failed to connect", "Could not resolve host", "Connection (reset|refused|timed out)",
  "Operation (timed out|too slow)", "returned error: (429|5\\d\\d)", "RPC failed", "early EOF", "unexpected disconnect",
  "SSL_ERROR_SYSCALL"].join("|"));

// A machine on GitHub sometimes doesn't reach github.com for some minutes.
// Any other error, such as a commit that isn't there, stays one at once.
export async function overNetwork(download, wait = (ms) => new Promise((done) => setTimeout(done, ms))) {
  for (const pause of [10_000, 60_000]) {
    try {
      return await download();
    } catch (error) {
      if (!NETWORK.test(error.message)) {
        throw error;
      }
    }
    await wait(pause);
  }
  return download();
}

// Puts the commit into the folder, with its repository. What is there already
// and unchanged stays; anything else is replaced as a whole. Git's own checkout
// could change line ends or run filters, so the files are written here.
export async function fetchSource(dir, url, commit) {
  try {
    if ((await checkSource(dir, commit, [])).ok) {
      return "there already";
    }
  } catch {
    // Nothing usable there.
  }
  await mkdir(dirname(dir), { recursive: true });
  const fresh = await mkdtemp(join(dirname(dir), `${basename(dir)}-`));
  try {
    await git(fresh, ["init", "-q", "--template="]);
    const slow = ["-c", "http.lowSpeedLimit=1000", "-c", "http.lowSpeedTime=30", "-c", "http.followRedirects=false"];
    await overNetwork(() =>
      git(fresh, [...slow, "fetch", "-q", "--depth", "1", "--no-tags", url, commit], { timeout: 600_000 }));
    const all = await entries(fresh, commit);
    const files = [...all].filter(([, { mode }]) => mode !== MODULE);
    const contents = await objects(fresh, "blob", files.map(([, { id }]) => id));
    for (const [path, { mode, id }] of files) {
      const target = join(fresh, path);
      await mkdir(dirname(target), { recursive: true });
      if (mode === LINK) {
        await symlink(contents.get(id), target);
      } else {
        await writeFile(target, contents.get(id), { flag: "wx" });
        await chmod(target, mode === PROGRAM ? 0o755 : 0o644);
      }
    }
    await rm(dir, { recursive: true, force: true });
    await rename(fresh, dir);
  } finally {
    await rm(fresh, { recursive: true, force: true });
  }
  return "fetched";
}
