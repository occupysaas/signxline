import { expect, test, vi } from "vitest";

import { t } from "../strings.ts";
import { ID, SESSION, at, fill, held, openApp, opened, press, refused, settle, type Answer } from "../test/server.ts";

const MINUTE = 60_000;
const SECOND = 1000;
const BACK = "https://app.example/back?event=session_timeout";
const dialog = (place: HTMLElement) => place.querySelector("dialog");
const title = (place: HTMLElement) => place.querySelector("h1")?.textContent;

async function pass(time: number) {
  await vi.advanceTimersByTimeAsync(time);
  await settle();
}

function open(...answers: Answer[]) {
  vi.useFakeTimers();
  return openApp("/s/t", opened(at("overview")), ...answers);
}

test("a warning comes two minutes before the end, and Stay asks for the state", async () => {
  const { place, calls } = await open({ body: at("overview") });
  await pass(18 * MINUTE - 1);
  expect(dialog(place)).toBeNull();
  await pass(1);
  expect(dialog(place)?.getAttribute("role")).toBe("alertdialog");
  expect(dialog(place)?.textContent).toContain(t("idle.two"));
  expect(document.activeElement?.textContent?.trim()).toBe(t("idle.stay"));
  await pass(MINUTE);
  const left = dialog(place)?.querySelector('[aria-live="polite"]');
  expect(left?.textContent).toBe(t("idle.one"));

  await press(place, t("idle.stay"));
  expect(calls.slice(1).map(({ method, path }) => [method, path])).toEqual([["GET", SESSION]]);
  expect(dialog(place)).toBeNull();
  expect(document.activeElement).toBe(place.querySelector("h1"));
  // From then on, all anew.
  await pass(18 * MINUTE - 1);
  expect(dialog(place)).toBeNull();
  await pass(1);
  expect(dialog(place)).not.toBeNull();
});

test("at the end a view goes back", async () => {
  const { place, replace } = await open(refused(401, "session_over", { redirect: BACK }));
  await pass(20 * MINUTE - 1);
  expect(replace).not.toHaveBeenCalled();
  await pass(1);
  // Nothing of the envelope is left. The server is asked when its time is surely over too:
  // earlier, asking would start it anew.
  expect(place.textContent).not.toContain("The lease");
  expect(replace).not.toHaveBeenCalled();
  await pass(SECOND);
  expect(replace.mock.calls).toEqual([[BACK]]);
});

test("a page opened by a link says that signing has ended", async () => {
  const { place, calls } = await open(refused(401, "session_over"));
  await pass(20 * MINUTE + SECOND);
  expect(title(place)).toBe(t("over.title"));
  expect(dialog(place)).toBeNull();
  await pass(60 * MINUTE);
  expect(calls).toHaveLength(2);
});

test("another tab has kept the session alive", async () => {
  const { place } = await open({ body: at("overview") });
  await pass(20 * MINUTE + SECOND);
  expect(title(place)).toBe(t("overview.title"));
  expect(dialog(place)).toBeNull();
});

test("any answer counts as activity", async () => {
  const { place } = await open({ body: at("fields") });
  await pass(17 * MINUTE);
  await press(place, t("continue"));
  await pass(17 * MINUTE);
  expect(dialog(place)).toBeNull();
  await pass(MINUTE);
  expect(dialog(place)).not.toBeNull();
});

test("a phone that slept past the end finds out when it wakes", async () => {
  const { place, calls } = await open(refused(401, "session_over"));
  // Its timers stood still.
  vi.setSystemTime(Date.now() + 30 * MINUTE);
  document.dispatchEvent(new Event("visibilitychange"));
  await settle();
  expect(calls).toHaveLength(2);
  expect(title(place)).toBe(t("over.title"));
});

test("Stay without a connection says so, and can be tried again", async () => {
  const { place } = await open("offline", { body: at("overview") });
  await pass(18 * MINUTE);
  await press(place, t("idle.stay"));
  expect(dialog(place)?.querySelector('[role="alert"]')?.textContent).toBe(t("error.offline"));
  await press(place, t("idle.stay"));
  expect(dialog(place)).toBeNull();
});

test("Escape stays", async () => {
  const { place, calls } = await open({ body: at("overview") });
  await pass(18 * MINUTE);
  dialog(place)?.dispatchEvent(new Event("cancel", { cancelable: true }));
  await settle();
  expect(calls).toHaveLength(2);
  expect(dialog(place)).toBeNull();
});

test("Stay keeps an open dialog, what is typed in it and the focus", async () => {
  const { place } = await open({ body: at("overview") });
  await press(place, t("decline"));
  const field = place.querySelector("textarea")!;
  await fill(field, "Too expensive");
  field.focus();
  await pass(18 * MINUTE);
  expect(place.querySelectorAll("dialog")).toHaveLength(2);
  await press(place, t("idle.stay"));
  expect(place.querySelectorAll("dialog")).toHaveLength(1);
  expect(place.querySelector("textarea")?.value).toBe("Too expensive");
  expect(document.activeElement).toBe(field);
});

test("a session of one minute warns at half its time", async () => {
  vi.useFakeTimers();
  const { place } = await openApp("/s/t", opened(at("overview", { idleSeconds: 60 })));
  await pass(MINUTE / 2 - 1);
  expect(dialog(place)).toBeNull();
  await pass(1);
  expect(dialog(place)?.textContent).toContain(t("idle.one"));
});

test.each(["done", "declined", "voided", "waiting", "locked"] as const)(
  "nothing ends at `%s`",
  async (step) => {
    vi.useFakeTimers();
    const { place, calls } = await openApp("/s/t", opened(at(step)));
    await pass(60 * MINUTE);
    expect(dialog(place)).toBeNull();
    expect(calls).toHaveLength(1);
  },
);

test("without a connection at the end, the documents are hidden until it is back", async () => {
  const { place, calls, replace } = await open("offline", "offline", refused(401, "session_over", { redirect: BACK }));
  await pass(20 * MINUTE + SECOND);
  expect(title(place)).toBe(t("problem.offline.title"));
  expect(place.textContent).not.toContain("The lease");
  await press(place, t("retry"));
  expect(replace).not.toHaveBeenCalled();
  window.dispatchEvent(new Event("online"));
  await settle();
  expect(replace.mock.calls).toEqual([[BACK]]);
  expect(calls[3].path).toBe(SESSION);
});

test("the time counts from the request, and the end is asked for after the answer's", async () => {
  vi.useFakeTimers();
  const slow = held();
  const { place, calls } = await openApp("/s/t", opened(at("overview")), slow.answer, "offline", refused(401, "session_over"));
  await press(place, t("continue"));
  await pass(10 * SECOND);
  await slow.give({ body: at("fields") });
  await pass(18 * MINUTE - 10 * SECOND - 1);
  expect(dialog(place)).toBeNull();
  await pass(1);
  expect(dialog(place)).not.toBeNull();
  await pass(2 * MINUTE);
  expect(calls).toHaveLength(3);
  expect(calls[2].path).toBe(SESSION + "/content");
  expect(dialog(place)).toBeNull();
  await pass(11 * SECOND);
  expect(calls).toHaveLength(4);
  expect(calls[3].path).toBe(SESSION);
});

test("a call that is under way at the end decides, or the end comes after it", async () => {
  const slow = held();
  const { place, calls } = await open(slow.answer, refused(401, "session_over"));
  await pass(20 * MINUTE - 10 * SECOND);
  await press(place, t("continue"));
  await pass(20 * SECOND);
  expect(calls).toHaveLength(2);
  await slow.give("offline");
  await pass(3 * SECOND);
  expect(calls).toHaveLength(3);
  expect(title(place)).toBe(t("over.title"));
});

test("the access code has a warning too", async () => {
  vi.useFakeTimers();
  const { place } = await openApp("/s/t", opened(at("access_code")));
  await pass(18 * MINUTE);
  expect(dialog(place)).not.toBeNull();
});

test("a limit of three minutes warns two minutes before", async () => {
  vi.useFakeTimers();
  const { place } = await openApp("/s/t", opened(at("overview", { idleSeconds: 180 })));
  await pass(MINUTE - 1);
  expect(dialog(place)).toBeNull();
  await pass(1);
  expect(dialog(place)).not.toBeNull();
});

test("two tabs that nobody uses end together", async () => {
  vi.useFakeTimers();
  // As the server does: every answer of a session that holds starts its time anew.
  let seen = 0;
  const server = ({ method }: { method: string }): Answer => {
    if (method === "GET" && Date.now() - seen >= 20 * MINUTE) {
      return refused(401, "session_over");
    }
    seen = Date.now();
    return method === "GET" ? { body: at("overview") } : opened(at("overview"));
  };
  const first = await openApp("/s/t", server);
  await pass(7 * MINUTE);
  const second = await openApp(`/signing/s/${ID}`, server);
  await pass(18 * MINUTE - 1);
  // The first has heard of the second.
  expect(dialog(first.place)).toBeNull();
  await pass(1);
  expect(dialog(first.place)).not.toBeNull();
  await press(second.place, t("idle.stay"));
  expect(dialog(first.place)).toBeNull();
  await pass(20 * MINUTE + SECOND);
  expect([title(first.place), title(second.place)]).toEqual([t("over.title"), t("over.title")]);
});
