// The secrets of this run that the harness holds or has read, for `redact`.
// Whoever makes or reads one keeps it here at once. The list of what counts as
// one is in results.mjs.

import { isLongEnough, redact } from "./results.mjs";

const kept = new Set();

export function keep(...secrets) {
  // Refuses what can't be told from text.
  redact("", secrets);
  secrets.forEach((secret) => kept.add(secret));
}

// Keeps what a link can hold: each part of its path and each value of its query.
// Short parts are no secrets, nor are the plain words of a path, such as
// `signing`: without them no log could be read.
export function keepLink(link) {
  const url = URL.parse(link);
  const path = url ? url.pathname.split("/").filter((part) => !/^[a-z-]{1,15}$/.test(part)) : [String(link)];
  for (const part of [...path, ...(url?.searchParams.values() ?? [])]) {
    if (isLongEnough(part)) {
      keep(part);
    }
  }
}

export const secrets = () => [...kept];

// A text for a person or a log, with all that is known by now.
export const hide = (text) => redact(text, secrets());
