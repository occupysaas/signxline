// Where the signer is on their way. The server decides it; the page shows it.

import { computed, ref } from "vue";

import { ApiError, answered, getState, later, open, resume, type Problem, type State, type Step } from "./api.ts";

const state = ref<State>({ step: "opening" });
const busy = ref(false);
/** The steps that show something of the envelope, or let one enter something. */
const LIVE: Step[] = ["access_code", "disclosure", "overview", "fields", "read_only"];
const live = computed(() => LIVE.includes(state.value.step));

/** The kind of address this page was opened at, if it had a token. */
let door: "link" | "view" | undefined;

/** One session per page, so everyone gets the same. */
export function useSession() {
  return { state, busy, live, run, background, start, leave, expire };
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

/** The state that an error is, if no screen can explain it. */
function ending(error: unknown): State | undefined {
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
}

async function ask(call: () => Promise<State | void>): Promise<State | void> {
  try {
    return await call();
  } catch (error) {
    const end = ending(error);
    if (end) {
      return end;
    }
    throw error;
  }
}

/** The device slept, or the network did, until the session's time was over. */
function overdue({ step, idleSeconds = 0 }: State) {
  return LIVE.includes(step) && Date.now() - answered.value.sent >= idleSeconds * 1000;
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
    // Such an answer may show documents that nobody may see any more.
    while (next && overdue(next)) {
      next = await ask(getState);
    }
  } finally {
    // Before the next screen is there, which may have a call of its own.
    busy.value = false;
  }
  if (next) {
    show(next);
  }
}

/**
 * Makes a call that loads or saves something beside the others, and gives its answer: none
 * if the page has gone on to another step instead.
 */
async function background<T>(call: () => Promise<T>): Promise<T | undefined> {
  const { step } = state.value;
  try {
    const answer = await call();
    return state.value.step === step ? answer : undefined;
  } catch (error) {
    if (state.value.step !== step) {
      return;
    }
    const end = ending(error);
    if (end) {
      return show(end) as undefined;
    }
    if (error instanceof ApiError && error.code === "wrong_step") {
      await run(getState);
      if (state.value.step !== step) {
        return;
      }
    }
    throw error;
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
  await enter(async () => {
    if (kind === "signing/s") {
      return resume(name);
    }
    const { id, state, redirect } = await open(door!, name);
    if (id) {
      window.history.replaceState(null, "", `/signing/s/${encodeURIComponent(id)}`);
    }
    return state ?? { step: "over", redirect };
  });
}

/** A call without which there is nothing to show: its errors are a problem of the page. */
async function enter(call: () => Promise<State>): Promise<void> {
  try {
    await run(call);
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

/**
 * The idle time is over: nothing is shown any more. The server knows where a view goes then.
 * It is asked when the time is surely over there too, since asking before that would start
 * it anew. A second more is for clocks that don't run alike.
 */
async function expire(): Promise<void> {
  const end = answered.value.received + (state.value.idleSeconds ?? 0) * 1000 + 1000;
  show({ step: "checking" });
  if (end > Date.now()) {
    await new Promise((resolve) => setTimeout(resolve, end - Date.now()));
  }
  await enter(getState);
}
