// The secrets of this run that the harness holds or has read, for `redact`.
// Whoever makes or reads one keeps it here at once. The list of what counts as
// one is in results.mjs.

import { redact } from "./results.mjs";

const kept = new Set();

export function keep(...secrets) {
  // Refuses what can't be told from text.
  redact("", secrets);
  secrets.forEach((secret) => kept.add(secret));
}

export const secrets = () => [...kept];

// A text for a person or a log, with all that is known by now.
export const hide = (text) => redact(text, secrets());
