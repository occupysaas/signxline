// Where the signer is on their way. The server decides it; the page shows it.

import { ref } from "vue";

import { ApiError, getState, later, open, resume, type Problem, type State } from "./api.ts";

const state = ref<State>({ step: "opening" });
const busy = ref(false);
/** The kind of address this page was opened at, if it had a token. */
let door: "link" | "view" | undefined;

/** One session per page, so everyone gets the same. */
export function useSession() {
  return { state, busy, run, start, leave, expire };
}

function show(next: State) {
  if (!next.redirect) {
    state.value = next;
  } else if (/^https?:\/\//i.test(next.redirect)) {
    state.value = { step: "leaving" };
    // This window, which may be a frame: a browser can refuse a frame that moves the
    // window around it. Replaced, so that Back doesn't lead to a page that has ended.
    window.location.replace(next.redirect);
  } else {
    state.value = { step: "over" };
  }
}

const fail = (problem: Problem) => show({ step: "problem", problem });

/** What the call answers. An error that no screen can explain becomes a state. */
async function ask(call: () => Promise<State | void>): Promise<State | void> {
  try {
    return await call();
  } catch (error) {
    const { code, redirect } = error instanceof ApiError ? error : new ApiError("fault");
    if (code === "session_over") {
      return { step: "over", redirect };
    }
    if (code === "no_cookie") {
      // It was set a moment ago, or this is a reload, perhaps in another browser.
      return { step: "problem", problem: door ? "cookies" : "no_session" };
    }
    if (code === "unknown_link") {
      return { step: "problem", problem: door ?? "link" };
    }
    throw error;
  }
}

/**
 * Makes a call and shows the state it answers. One at a time: while `busy`, it does
 * nothing, so a second tap is harmless. It rejects with the errors that the screen
 * explains, such as `wrong_code` or `offline`.
 */
async function run(call: () => Promise<State | void>): Promise<void> {
  if (busy.value) {
    return;
  }
  busy.value = true;
  let next: State | void;
  try {
    next = await ask(call).catch(async (error) => {
      if (!(error instanceof ApiError) || error.code !== "wrong_step") {
        throw error;
      }
      // Another tab or device was faster.
      const now = await ask(getState);
      if (now?.step === state.value.step) {
        throw error;
      }
      return now;
    });
  } finally {
    // Before the next screen is there, which may have a call of its own.
    busy.value = false;
  }
  if (next) {
    show(next);
  }
}

/** Opens what the address names. The token leaves the address bar once it is used. */
async function start(): Promise<void> {
  const [, kind, name] =
    window.location.pathname.match(/^\/(s|signing\/view|signing\/s)\/([^/]+)$/) ?? [];
  if (!name) {
    return fail("link");
  }
  if (kind !== "signing/s") {
    door = kind === "s" ? "link" : "view";
  }
  try {
    await run(async () => {
      if (!door) {
        return resume(name);
      }
      const { id, state, redirect } = await open(door, name);
      if (id) {
        window.history.replaceState(null, "", `/signing/s/${encodeURIComponent(id)}`);
      }
      return state ?? { step: "over", redirect };
    });
  } catch (error) {
    const code = error instanceof ApiError ? error.code : "";
    fail(code === "offline" ? "offline" : code === "too_many_requests" ? "too_many" : "fault");
  }
}

/** "Finish later". */
function leave(): Promise<void> {
  return run(async () => {
    const next = await later();
    return next.redirect ? next : { step: "later" };
  });
}

/** The idle time is over. The server knows where a view goes then. */
async function expire(): Promise<void> {
  await run(getState).catch(() => show({ step: "over" }));
}
