import { expect, test, vi } from "vitest";

import { t } from "../strings.ts";
import { SESSION, at, fill, openApp, opened, press, refused, settle, type Answer } from "../test/server.ts";

const MINUTE = 60_000;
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
  const { replace } = await open(refused(401, "session_over", { redirect: BACK }));
  await pass(20 * MINUTE - 1);
  expect(replace).not.toHaveBeenCalled();
  await pass(1);
  expect(replace.mock.calls).toEqual([[BACK]]);
});

test.each([
  ["the server says so", refused(401, "session_over")],
  ["nobody can be asked", "offline" as const],
])("at the end the page says that signing has ended: %s", async (_, answer) => {
  const { place, calls } = await open(answer);
  await pass(20 * MINUTE);
  expect(title(place)).toBe(t("over.title"));
  expect(dialog(place)).toBeNull();
  await pass(60 * MINUTE);
  expect(calls).toHaveLength(2);
});

test("another tab has kept the session alive", async () => {
  const { place } = await open({ body: at("overview") });
  await pass(20 * MINUTE);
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
