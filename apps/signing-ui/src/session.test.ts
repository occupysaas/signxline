import { expect, test, vi } from "vitest";

import { ID, SESSION, at, fresh, held, opened, refused, serve, visit, type Answer } from "./test/server.ts";

const TOKEN = "a-secret-token";
const BACK = "https://app.example/back?event=";

async function begin(path: string, ...answers: Answer[]) {
  const replace = visit(path);
  const calls = serve(...answers);
  const { api, session } = await fresh();
  await session.useSession().start();
  return { api, calls, replace, ...session.useSession() };
}

test.each([
  ["link", `/s/${TOKEN}`],
  ["view", `/signing/view/${TOKEN}`],
])("the token of a %s leaves the address bar", async (kind, path) => {
  const push = vi.spyOn(history, "pushState");
  const log = [vi.spyOn(console, "log"), vi.spyOn(console, "warn"), vi.spyOn(console, "error")];
  const before = history.length;
  const { calls, state } = await begin(path, opened(at("overview")));
  expect(location.pathname).toBe(`/signing/s/${ID}`);
  expect(history.length).toBe(before);
  expect(push).not.toHaveBeenCalled();
  // One request is all the opening takes.
  expect(calls).toHaveLength(1);
  expect(calls[0].body).toEqual({ kind, token: TOKEN });
  expect(state.value.step).toBe("overview");
  expect(JSON.stringify([state.value, history.state, { ...localStorage }, { ...sessionStorage }]))
    .not.toContain(TOKEN);
  log.forEach((spy) => expect(spy).not.toHaveBeenCalled());

  // A reload.
  const again = await begin(location.pathname, { body: at("overview") });
  expect(again.calls.map(({ method, path }) => [method, path])).toEqual([["GET", SESSION]]);
  expect(again.state.value.step).toBe("overview");
});

test("a finished link has no session, and says so", async () => {
  const { state, replace } = await begin(`/s/${TOKEN}`, { body: { state: { step: "done", idleSeconds: 1200 } } });
  expect(state.value.step).toBe("done");
  expect(replace).not.toHaveBeenCalled();
});

test("a redirect stays in the frame", async () => {
  const top = vi.fn();
  vi.stubGlobal("top", { location: { replace: top, assign: top } });
  const { state, replace } = await begin(`/signing/view/${TOKEN}`, {
    body: { redirect: `${BACK}ttl_expired` },
  });
  expect(replace.mock.calls).toEqual([[`${BACK}ttl_expired`]]);
  expect(top).not.toHaveBeenCalled();
  expect(state.value.step).toBe("leaving");
});

test.each(["locked", "done", "declined", "voided"] as const)(
  "at `%s` a view goes back to the sender's app",
  async (step) => {
    const { state, replace } = await begin(`/signing/view/${TOKEN}`, opened(at(step, { redirect: `${BACK}x` })));
    expect(replace.mock.calls).toEqual([[`${BACK}x`]]);
    expect(state.value.step).toBe("leaving");
  },
);

test("an address that isn't one of the web is not followed", async () => {
  const { state, replace } = await begin(`/signing/view/${TOKEN}`, { body: { redirect: "javascript:alert(1)" } });
  expect(replace).not.toHaveBeenCalled();
  expect(state.value.step).toBe("over");
});

test("blocked cookies are told, and the token isn't sent again", async () => {
  const { api, calls, run, state } = await begin(
    `/s/${TOKEN}`,
    opened(at("overview")),
    refused(401, "no_cookie"),
  );
  await run(api.goOn);
  expect(state.value).toEqual({ step: "problem", problem: "cookies" });
  expect(calls.map(({ path }) => path)).toEqual(["/signing/api/sessions", `${SESSION}/continue`]);
});

test("a reload without the cookie is another problem", async () => {
  const { state } = await begin(`/signing/s/${ID}`, refused(401, "no_cookie"));
  expect(state.value).toEqual({ step: "problem", problem: "no_session" });
});

test("an ended session goes back, or says that it has ended", async () => {
  const back = await begin(
    `/signing/s/${ID}`,
    refused(401, "session_over", { redirect: `${BACK}session_timeout` }),
  );
  expect(back.replace.mock.calls).toEqual([[`${BACK}session_timeout`]]);
  vi.restoreAllMocks();
  const { state, replace } = await begin(`/signing/s/${ID}`, refused(401, "session_over"));
  expect(state.value.step).toBe("over");
  expect(replace).not.toHaveBeenCalled();
});

test.each([
  [refused(404, "unknown_link"), "link"],
  ["offline" as const, "offline"],
  [{ status: 500 }, "fault"],
  [refused(429, "too_many_requests"), "too_many"],
])("an opening that fails says why", async (answer, problem) => {
  const { state } = await begin(`/s/${TOKEN}`, answer);
  expect(state.value).toEqual({ step: "problem", problem });
});

test("a view that nobody knows, and an address that is none", async () => {
  const view = await begin(`/signing/view/${TOKEN}`, refused(404, "unknown_link"));
  expect(view.state.value).toEqual({ step: "problem", problem: "view" });
  const none = await begin("/signing/elsewhere");
  expect(none.state.value).toEqual({ step: "problem", problem: "link" });
  expect(none.calls).toHaveLength(0);
});

test("after a lost connection the same address opens again", async () => {
  const { calls, start, state } = await begin(`/s/${TOKEN}`, "offline", opened(at("overview")));
  expect(location.pathname).toBe(`/s/${TOKEN}`);
  await start();
  expect(state.value.step).toBe("overview");
  expect(calls[1].body).toEqual({ kind: "link", token: TOKEN });
});

test("a step that is over leads to the one that is next", async () => {
  const { api, calls, run, state } = await begin(
    `/signing/s/${ID}`,
    { body: at("overview") },
    refused(409, "wrong_step"),
    { body: at("fields") },
  );
  await run(api.goOn);
  expect(state.value.step).toBe("fields");
  expect(calls).toHaveLength(3);
});

test("a step that is refused though it is next is an error", async () => {
  const same = { body: at("overview") };
  const { api, run } = await begin(`/signing/s/${ID}`, same, refused(409, "wrong_step"), same);
  await expect(run(api.goOn)).rejects.toMatchObject({ code: "wrong_step" });
});

test("what the screen can explain is left to it", async () => {
  const { api, busy, run, state } = await begin(
    `/signing/s/${ID}`,
    { body: at("access_code") },
    refused(403, "wrong_code"),
    "offline",
  );
  await expect(run(() => api.sendCode("x"))).rejects.toMatchObject({ code: "wrong_code" });
  await expect(run(() => api.sendCode("x"))).rejects.toMatchObject({ code: "offline" });
  expect(state.value.step).toBe("access_code");
  expect(busy.value).toBe(false);
});

test("a second tap sends nothing", async () => {
  const slow = held();
  const { api, busy, calls, run, state } = await begin(`/signing/s/${ID}`, { body: at("overview") }, slow.answer);
  const first = run(api.goOn);
  expect(busy.value).toBe(true);
  await run(api.goOn);
  await slow.give({ body: at("fields") });
  await first;
  expect(calls).toHaveLength(2);
  expect(state.value.step).toBe("fields");
});

test("finishing later goes back, or says how to come back", async () => {
  const redirect = `${BACK}cancel`;
  const view = await begin(`/signing/s/${ID}`, { body: at("overview") }, { body: at("overview", { redirect }) });
  await view.leave();
  expect(view.replace.mock.calls).toEqual([[redirect]]);
  const link = await begin(`/signing/s/${ID}`, { body: at("overview") }, { body: at("overview") });
  await link.leave();
  expect(link.state.value.step).toBe("later");
});

test("an answer that comes after the idle time isn't shown unasked", async () => {
  vi.useFakeTimers();
  const slow = held();
  const { api, calls, run, state } = await begin(
    `/signing/s/${ID}`,
    { body: at("overview") },
    slow.answer,
    refused(401, "session_over"),
  );
  const asked = run(api.goOn);
  // The device slept.
  vi.setSystemTime(Date.now() + 20 * 60_000);
  await slow.give({ body: at("fields") });
  await asked;
  expect(calls).toHaveLength(3);
  expect(state.value.step).toBe("over");
});

test("a late answer that ends the signing needs no other", async () => {
  vi.useFakeTimers();
  const slow = held();
  const { api, calls, run, state } = await begin(`/signing/s/${ID}`, { body: at("overview") }, slow.answer);
  const asked = run(() => api.decline("No"));
  vi.setSystemTime(Date.now() + 20 * 60_000);
  await slow.give({ body: at("declined") });
  await asked;
  expect(calls).toHaveLength(2);
  expect(state.value.step).toBe("declined");
});

const framed = { body: { id: ID, secret: "frame-key", state: at("overview") } };

test("a frame reloads with its own secret and forgets it on timeout", async () => {
  const first = await begin("/signing/view/t", framed);
  expect(first.calls[0].headers.has("authorization")).toBe(false);
  expect(sessionStorage.getItem(SESSION)).toBe("frame-key");
  expect(JSON.stringify([location.href, history.state, first.state.value])).not.toContain("frame-key");
  const reload = await begin(location.pathname, { body: at("overview") }, refused(401, "session_over"));
  await reload.run(reload.api.goOn);
  expect(reload.calls.map(call => call.headers.get("authorization"))).toEqual(["Bearer frame-key", "Bearer frame-key"]);
  expect(sessionStorage.getItem(SESSION)).toBeNull();
});

test("a frame can sign when storage throws", async () => {
  const blocked = () => { throw new Error(); };
  vi.stubGlobal("sessionStorage", { getItem: blocked, setItem: blocked, removeItem: blocked });
  const { run, api, calls, state } = await begin("/signing/view/t", framed, { body: at("done") });
  await run(api.goOn);
  expect(calls[1].headers.get("authorization")).toBe("Bearer frame-key");
  expect(state.value.step).toBe("done");
});

test.each(["done", "declined", "voided", "locked"] as const)("a frame clears its secret on %s and return", async step => {
  const { run, api } = await begin("/signing/view/t", framed, { body: at(step, { redirect: BACK + step }) });
  expect(sessionStorage.getItem(SESSION)).toBe("frame-key");
  await run(api.goOn);
  expect(sessionStorage.getItem(SESSION)).toBeNull();
});
