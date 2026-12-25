import { expect, test, vi } from "vitest";
import { at, fill, held, openApp, opened, pages, press, refused, serve, settle } from "../test/server.ts";
import { useFields } from "./store.ts";

const saved = { status: 204 };
const online = () => window.dispatchEvent(new Event("online"));

test("saves carry a rising seq and only a 204 saves the latest edit", async () => {
  const first = held();
  const last = held();
  const calls = serve(first.answer, refused(409, "behind", { seq: 20 }), last.answer, saved);
  const f = useFields(pages());
  f.set("Town", "a");
  const flush = f.flush();
  f.set("Town", "b");
  const again = f.flush();
  expect(calls).toHaveLength(1);
  await first.give(saved);
  expect(calls.map(c => c.body)).toEqual([
    { seq: 5, value: "a" }, { seq: 6, value: "b" }, { seq: 21, value: "b" },
  ]);
  expect(f.status.Town).toBe("saving");
  await last.give({ body: {} });
  expect(await flush).toBe(false);
  expect(await again).toBe(false);
  expect(f.status.Town).toBe("unsaved");
  expect(await f.flush()).toBe(true);
  expect(f.status.Town).toBe("saved");
});

test("a lost connection retries after 1, 2, 4 … 30 seconds and on online", async () => {
  vi.useFakeTimers();
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body: pages() },
    ...Array(8).fill("offline"), saved);
  const input = place.querySelector("input")!;
  input.focus();
  await fill(input, "here");
  expect(calls).toHaveLength(2);
  input.blur();
  await settle();
  expect(place.textContent).toMatch(/not saved/i);
  expect(place.textContent).toContain("Town");
  const closing = () => window.dispatchEvent(new Event("beforeunload", { cancelable: true }));
  expect(closing()).toBe(false);
  for (const delay of [1, 2, 4, 8, 16, 30, 30]) {
    const count = calls.length;
    await vi.advanceTimersByTimeAsync(delay * 1000 - 1);
    expect(calls).toHaveLength(count);
    await vi.advanceTimersByTimeAsync(1);
    expect(calls).toHaveLength(count + 1);
  }
  online();
  await settle();
  expect(input.value).toBe("here");
  expect(closing()).toBe(true);
  expect(place.textContent).not.toMatch(/not saved/i);
});

test.each(["link", "view"])("a session that ended offline – %s", async (kind) => {
  vi.useFakeTimers();
  const link = kind === "link";
  const { place, calls, replace } = await openApp(link ? "/s/secret" : "/signing/view/once",
    opened(at("fields")), { body: pages() }, "offline",
    refused(401, "session_over", link ? {} : { redirect: "https://back.example/" }),
    { body: { id: "new", state: at("fields") } }, { body: pages() }, saved);
  const input = place.querySelector("input")!;
  input.focus();
  await fill(input, "private");
  input.blur();
  await settle();
  online();
  await settle();
  await settle();
  if (link) {
    expect(calls[4].body).toEqual({ kind: "link", token: "secret" });
    expect(location.pathname).toBe("/signing/s/new");
    expect(calls.at(-1)).toMatchObject({ path: "/signing/api/sessions/new/values/Town",
      body: { value: "private", seq: 7 } });
  } else {
    expect(calls).toHaveLength(4);
    expect(place.textContent).toContain("Town");
    expect(place.textContent).not.toContain("private");
    expect(replace).not.toHaveBeenCalled();
    await press(place, "Close");
    expect(replace).toHaveBeenCalledWith("https://back.example/");
  }
});

test("a mode change waits for flush and stays on failure", async () => {
  const answer = held();
  serve(answer.answer, saved);
  const f = useFields(pages());
  f.set("Town", "here");
  const switchMode = vi.fn();
  const change = f.proceed(switchMode);
  await settle();
  expect(switchMode).not.toHaveBeenCalled();
  await answer.give("offline");
  await change;
  expect(switchMode).not.toHaveBeenCalled();
  expect(f.warning).toMatch(/not saved/i);
  await f.proceed(switchMode);
  expect(switchMode).toHaveBeenCalledOnce();
});

test("offline through the idle check, then a new access code before replay", async () => {
  vi.useFakeTimers();
  const { place, calls } = await openApp("/s/t", opened(at("fields", { idleSeconds: 4 })), { body: pages() },
    "offline", "offline", "offline", "offline", refused(401, "session_over"),
    { body: { id: "second", state: at("access_code") } }, { body: at("fields") }, { body: pages() }, saved);
  const input = place.querySelector("input")!;
  input.focus();
  await fill(input, "private");
  input.blur();
  await settle();
  await vi.advanceTimersByTimeAsync(5000);
  expect(place.textContent).toContain("No connection");
  expect(place.textContent).not.toContain("lease.pdf");
  online();
  await settle();
  await settle();
  expect(place.textContent).toContain("Enter your access code");
  expect(place.textContent).not.toContain("private");
  await fill(place.querySelector("input")!, "test");
  await press(place, "Continue");
  await settle();
  expect(calls.at(-1)).toMatchObject({ path: "/signing/api/sessions/second/values/Town",
    body: { seq: 8, value: "private" } });
});

test("a lost connection twice, then a successful automatic save", async () => {
  vi.useFakeTimers();
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body: pages() },
    "offline", "offline", saved);
  const input = place.querySelector("input")!;
  input.focus();
  await fill(input, "here");
  input.blur();
  await settle();
  await vi.advanceTimersByTimeAsync(2999);
  expect(calls).toHaveLength(4);
  expect(place.textContent).toContain("not saved");
  await vi.advanceTimersByTimeAsync(1);
  expect(calls).toHaveLength(5);
  expect(place.textContent).toContain("Saved");
  expect(input.value).toBe("here");
});

test("a refused replacement session does not keep opening more sessions", async () => {
  const ended = refused(401, "session_over");
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body: pages() },
    ended, opened(at("fields")), { body: pages() }, ended);
  const input = place.querySelector("input")!;
  input.focus();
  await fill(input, "here");
  input.blur();
  await settle();
  await settle();
  await settle();
  expect(calls).toHaveLength(6);
  expect(place.textContent).toContain("Town");
  expect(place.textContent).not.toContain("here");
});

test("a different revision drops the old draft and a new edit can reopen", async () => {
  const ended = refused(401, "session_over");
  const changed = { ...pages(), revision: "updated" };
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body: pages() },
    ended, opened(at("fields")), { body: changed }, ended, opened(at("fields")), { body: changed }, saved);
  for (const edit of ["old", "new"]) {
    const input = place.querySelector("input")!;
    if (edit === "new") {
      expect(input.value).toBe("");
      expect(calls).toHaveLength(5);
    }
    await fill(input, edit);
    input.dispatchEvent(new Event("blur"));
    await settle();
    await settle();
  }
  expect(calls[8]?.body).toMatchObject({ value: "new" });
});

test.each([refused(404, "unknown_link"), opened(at("done"))])("a terminal replacement lists lost labels %j", async answer => {
  const { place, draft } = await openApp("/s/t", opened(at("fields")), { body: pages() },
    refused(401, "session_over"), answer);
  const input = place.querySelector("input")!;
  await fill(input, "secret");
  input.dispatchEvent(new Event("blur"));
  await settle();
  await settle();
  expect(place.textContent).toContain("Town");
  expect(place.textContent).not.toContain("secret");
  expect(draft.size).toBe(0);
});

test("the end forgets the original link", async () => {
  const { run, calls, draft } = await openApp("/s/t", opened(at("done")));
  draft.set("A", { label: "A", revision: "r", seq: 1, value: true });
  await run(async () => at("over"));
  await settle();
  expect(calls).toHaveLength(1);
});

test("waiting blocks edits and disposal stops a queued save", async () => {
  const { effectScope } = await import("vue");
  const scope = effectScope();
  const wait = held();
  const calls = serve(wait.answer, saved);
  const f = scope.run(() => useFields(pages()))!;
  f.set("Town", "first");
  const saving = f.save("Town");
  f.set("Town", "second");
  const finishing = f.proceed(() => {});
  f.set("Town", "third");
  expect.soft(f.values.Town).toBe("second");
  scope.stop();
  await wait.give(saved);
  await saving;
  await finishing;
  expect(calls).toHaveLength(1);
});

test("editing again dismisses the old failure before saving", async () => {
  vi.useFakeTimers();
  serve("offline");
  const f = useFields(pages());
  f.set("Town", "a");
  await f.save("Town");
  expect(f.failed.has("Town")).toBe(true);
  f.set("Town", "b");
  expect(f.failed.has("Town")).toBe(false);
});
