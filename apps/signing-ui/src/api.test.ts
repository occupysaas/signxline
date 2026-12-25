import { expect, test, vi } from "vitest";

import { ApiError } from "./api.ts";
import { ID, SESSION, at, fresh, held, opened, refused, serve } from "./test/server.ts";

const TOKEN = "a-secret-token";

test("each call has its method, path and body", async () => {
  const png = new Blob(["png"], { type: "image/png" });
  const state = { body: at("overview") };
  const calls = serve(
    opened(at("overview")),
    ...[state, state, { body: { text: "T" } }, state, state, { body: { revision: "r" } }],
    ...[{ status: 204 }, { status: 201, body: { id: "adoption" } }, state, state, state],
  );
  const { api } = await fresh();
  await api.open("link", TOKEN);
  await api.getState();
  await api.sendCode("AbC9");
  await api.disclosure();
  await api.accept("hash");
  await api.goOn();
  await api.content();
  await api.saveValue("a/b", 3, null);
  expect(await api.putSignature("initials", png, "typed", "A font")).toBe("adoption");
  await api.finish("r", { f1: true });
  await api.later();
  await api.decline("No");
  expect(calls.map(({ method, path, body }) => [method, path, body])).toEqual([
    ["POST", "/signing/api/sessions", { kind: "link", token: TOKEN }],
    ["GET", SESSION, undefined],
    ["POST", `${SESSION}/access-code`, { code: "AbC9" }],
    ["GET", `${SESSION}/disclosure`, undefined],
    ["POST", `${SESSION}/disclosure`, { hash: "hash" }],
    ["POST", `${SESSION}/continue`, undefined],
    ["GET", `${SESSION}/content`, undefined],
    ["PUT", `${SESSION}/values/a%2Fb`, { seq: 3, value: null }],
    ["POST", `${SESSION}/signatures/initials?method=typed&font=A+font`, png],
    ["POST", `${SESSION}/finish`, { revision: "r", values: { f1: true } }],
    ["POST", `${SESSION}/later`, undefined],
    ["POST", `${SESSION}/decline`, { reason: "No" }],
  ]);
  for (const { path, headers } of calls) {
    expect(headers.get("x-signxline-signing")).toBe("1");
    expect(path).not.toContain(TOKEN);
  }
  expect(calls[0].headers.get("content-type")).toBe("application/json");
  expect(calls[8].headers.get("content-type")).toBe("image/png");
});

test("an error has the server's code and what belongs to it", async () => {
  const redirect = "https://app.example/back?event=session_timeout";
  serve(
    refused(401, "session_over", { redirect }),
    refused(422, "missing_values", { fields: ["f1", "f2"] }),
    refused(409, "behind", { seq: 7 }),
  );
  const { api } = await fresh();
  await expect(api.resume(ID)).rejects.toMatchObject({ code: "session_over", redirect });
  await expect(api.finish("r", {})).rejects.toMatchObject({ fields: ["f1", "f2"] });
  await expect(api.saveValue("f", 1, "x")).rejects.toMatchObject({ code: "behind", seq: 7 });
});

test.each([
  ["a lost connection", "offline" as const, "offline"],
  ["a fault of the server", { status: 500 }, "fault"],
  ["an answer that is no JSON object", { status: 502, body: "x" }, "fault"],
  ["success without a body", { status: 200 }, "fault"],
])("%s has a code of the page's own, and no token", async (_, answer, code) => {
  serve(answer);
  const { api } = await fresh();
  const error = await api.open("view", TOKEN).then(() => undefined, (error: ApiError) => error);
  expect(error).toMatchObject({ name: "ApiError", code });
  expect(`${error} ${JSON.stringify(error)} ${error?.stack} ${error?.cause}`).not.toContain(TOKEN);
});

test("a server that never answers is a lost connection after a minute", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("fetch", (_: string, { signal }: RequestInit) =>
    new Promise((_, reject) => signal?.addEventListener("abort", () => reject(signal.reason))),
  );
  const { api } = await fresh();
  const asked = expect(api.open("link", TOKEN)).rejects.toMatchObject({ code: "offline" });
  await vi.advanceTimersByTimeAsync(60_000);
  await asked;
});

test("only an answer that renewed the session counts, from when it was asked for", async () => {
  vi.useFakeTimers({ now: 1000 });
  const slow = held();
  serve(opened(at("access_code")), slow.answer, "offline", { status: 500 }, { status: 403 }, refused(401, "session_over"));
  const { api } = await fresh();
  await api.open("link", TOKEN);
  expect(api.answered.value).toEqual({ sent: 1000, received: 1000 });
  vi.setSystemTime(2000);
  const wrong = api.sendCode("x").catch(() => {});
  vi.setSystemTime(2500);
  await slow.give(refused(403, "wrong_code"));
  await wrong;
  expect(api.answered.value).toEqual({ sent: 2000, received: 2500 });
  vi.setSystemTime(3000);
  for (let i = 0; i < 4; i++) {
    await api.getState().catch(() => {});
  }
  expect(api.answered.value.sent).toBe(2000);
});

test("a link that opens no session starts no idle time", async () => {
  serve({ body: { state: { step: "done", idleSeconds: 1200 } } }, refused(400, "invalid_value"));
  const { api } = await fresh();
  await api.open("link", TOKEN);
  await api.open("link", TOKEN).catch(() => {});
  expect(api.answered.value.sent).toBe(0);
});

test("an old session's late answer cannot renew its replacement", async () => {
  vi.useFakeTimers();
  const { api } = await fresh();
  const old = held();
  serve(old.answer, { body: at("fields") });
  const pending = api.resume("old");
  await api.resume("new");
  const times = { ...api.answered.value };
  vi.advanceTimersByTime(1000);
  await old.give({ body: at("fields") });
  await pending;
  expect(api.answered.value).toEqual(times);
});
