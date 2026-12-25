import { expect, test } from "vitest";

import { t } from "../strings.ts";
import { ID, at, held, openApp, opened, press, refused, settle } from "../test/server.ts";

test("blocked cookies are explained, without a way to loop", async () => {
  const { place, calls } = await openApp("/signing/view/t", opened(at("overview")), refused(401, "no_cookie"));
  await press(place, t("continue"));
  expect(place.querySelector("h1")?.textContent).toBe(t("problem.cookies.title"));
  expect(place.textContent).toContain(t("problem.cookies.text"));
  expect(place.querySelector("button")).toBeNull();
  expect(calls).toHaveLength(2);
});

test.each([
  ["/s/t", refused(404, "unknown_link"), "problem.link.title"],
  ["/signing/view/t", refused(404, "unknown_link"), "problem.view.title"],
  [`/signing/s/${ID}`, refused(401, "no_cookie"), "problem.no_session.title"],
] as const)("%s has a problem that trying again doesn't solve", async (path, answer, title) => {
  const { place } = await openApp(path, answer);
  expect(place.querySelector("h1")?.textContent).toBe(t(title));
  expect(place.querySelector("button")).toBeNull();
});

test.each([
  ["offline" as const, "problem.offline.title"],
  [{ status: 500 }, "problem.fault.title"],
  [refused(429, "too_many_requests"), "problem.too_many.title"],
] as const)("what may pass can be tried again", async (answer, title) => {
  const { place } = await openApp("/s/t", answer, "offline", opened(at("overview")));
  expect(place.querySelector("h1")?.textContent).toBe(t(title));
  await press(place, t("retry"));
  expect(place.querySelector("h1")?.textContent).toBe(t("problem.offline.title"));
  expect(document.activeElement).toBe(place.querySelector(title === "problem.offline.title" ? "button" : "h1"));
  expect(place.querySelector('[role="alert"]')?.textContent).toBe(t("problem.still"));
  await press(place, t("retry"));
  expect(place.querySelector("h1")?.textContent).toBe(t("overview.title"));
});

test("a second tap says nothing before the answer", async () => {
  const slow = held();
  const { place, calls } = await openApp("/s/t", "offline", slow.answer);
  await press(place, t("retry"));
  await press(place, t("retry"));
  expect(place.querySelector('[role="alert"]')).toBeNull();
  expect(calls).toHaveLength(2);
});

test("it goes on by itself when the connection is back", async () => {
  const { place, calls } = await openApp("/s/t", "offline", opened(at("overview")));
  window.dispatchEvent(new Event("online"));
  await settle();
  expect(place.querySelector("h1")?.textContent).toBe(t("overview.title"));
  window.dispatchEvent(new Event("online"));
  await settle();
  expect(calls).toHaveLength(2);
});
