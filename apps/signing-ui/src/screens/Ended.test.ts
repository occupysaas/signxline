import { expect, test } from "vitest";

import { t } from "../strings.ts";
import { ID, at, openApp, opened, press, refused } from "../test/server.ts";

test("a finished link shows nothing of the envelope", async () => {
  const { place } = await openApp("/s/t", { body: { state: { step: "done", idleSeconds: 1200 } } });
  expect(place.querySelector("h1")?.textContent).toBe(t("done.title"));
  expect(place.querySelector("dl, button")).toBeNull();
});

test("an ended session says how to go on", async () => {
  const { place } = await openApp(`/signing/s/${ID}`, refused(401, "session_over"));
  expect(place.querySelector("h1")?.textContent).toBe(t("over.title"));
  expect(place.textContent).toContain(t("over.text"));
  expect(place.textContent).toContain(t("again"));
});

test("whoever waits can look again", async () => {
  const waiting = { step: "waiting", idleSeconds: 1200 } as const;
  const { place } = await openApp("/s/t", opened(waiting), { body: waiting }, "offline", { body: at("overview") });
  const alert = () => place.querySelector('[role="alert"]')?.textContent;
  await press(place, t("waiting.again"));
  expect(alert()).toBe(t("waiting.still"));
  await press(place, t("waiting.again"));
  expect(alert()).toBe(t("error.offline"));
  await press(place, t("waiting.again"));
  expect(place.querySelector("h1")?.textContent).toBe(t("overview.title"));
});
