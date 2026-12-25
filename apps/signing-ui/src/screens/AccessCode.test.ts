import { expect, test } from "vitest";

import { t } from "../strings.ts";
import { at, fill, held, openApp, opened, press, refused } from "../test/server.ts";

const before = { step: "access_code", idleSeconds: 1200 } as const;
const UNTIL = "2027-01-15T08:15:00Z";

const input = (place: HTMLElement) => place.querySelector("input")!;

/** The words that a screen reader reads with the field. */
const described = (field: HTMLElement) =>
  (field.getAttribute("aria-describedby") ?? "")
    .split(" ")
    .map((id) => document.getElementById(id)?.textContent)
    .join(" ");

test("the field has a label and changes nothing that is typed", async () => {
  const { place } = await openApp("/s/t", opened(before));
  const field = input(place);
  expect(place.querySelector(`label[for="${field.id}"]`)?.textContent).toBe(t("code.label"));
  expect(field.getAttribute("autocapitalize")).toBe("none");
  expect(field.getAttribute("autocomplete")).toBe("off");
  expect(field.hasAttribute("aria-invalid")).toBe(false);
});

test("a right code goes on, sent as it was typed", async () => {
  const { place, calls } = await openApp("/s/t", opened(before), { body: at("overview") });
  await fill(input(place), "AbC 9");
  await press(place, t("continue"));
  expect(calls[1].body).toEqual({ code: "AbC 9" });
  expect(place.querySelector("h1")?.textContent).toBe(t("overview.title"));
});

test.each([
  ["", t("code.empty")],
  ["  ", t("code.empty")],
  ["wrong", t("code.wrong")],
  ["wrong ", t("code.wrong_space")],
])("the code %j is refused at its field, and stays there", async (code, words) => {
  const { place, calls } = await openApp("/s/t", opened(before), refused(403, "wrong_code"));
  await fill(input(place), code);
  await press(place, t("continue"));
  const field = input(place);
  expect(calls.slice(1).map(({ body }) => body)).toEqual(code.trim() ? [{ code }] : []);
  expect(described(field)).toContain(words);
  expect(field.getAttribute("aria-invalid")).toBe("true");
  expect(document.activeElement).toBe(field);
  expect(field.value).toBe(code);
});

test("a lost connection is not the code's fault", async () => {
  const { place } = await openApp("/s/t", opened(before), "offline");
  await fill(input(place), "right");
  await press(place, t("continue"));
  expect(place.querySelector('[role="alert"]')?.textContent).toBe(t("error.offline"));
  expect(input(place).hasAttribute("aria-invalid")).toBe(false);
  expect(input(place).value).toBe("right");
});

test("the last wrong code locks, with the time it ends", async () => {
  const locked = { step: "locked", idleSeconds: 1200, lockedUntil: UNTIL } as const;
  const { place, calls } = await openApp("/s/t", opened(before), { body: locked }, { body: locked }, { body: before });
  await fill(input(place), "wrong");
  await press(place, t("continue"));
  const time = place.querySelector("time");
  expect(place.querySelector("h1")?.textContent).toBe(t("locked.title"));
  expect(time?.getAttribute("datetime")).toBe(UNTIL);
  expect(time?.textContent).toMatch(/\d/);
  expect(place.querySelector("input")).toBeNull();

  await press(place, t("retry"));
  expect(calls[2].method).toBe("GET");
  expect(place.querySelector('[role="alert"]')?.textContent).toBe(t("locked.still"));
  await press(place, t("retry"));
  expect(input(place).value).toBe("");
});

test("the answer belongs to the code that was sent", async () => {
  const slow = held();
  const { place } = await openApp("/s/t", opened(before), slow.answer);
  await fill(input(place), "wrong ");
  await press(place, t("continue"));
  expect(input(place).readOnly).toBe(true);
  await fill(input(place), "other");
  await slow.give(refused(403, "wrong_code"));
  expect(described(input(place))).toContain(t("code.wrong_space"));
  expect(input(place).readOnly).toBe(false);
});

test("a second tap says nothing before the answer", async () => {
  const slow = held();
  const locked = { step: "locked", idleSeconds: 1200, lockedUntil: UNTIL } as const;
  const { place, calls } = await openApp("/s/t", opened(locked), slow.answer);
  await press(place, t("retry"));
  await press(place, t("retry"));
  expect(place.querySelector('[role="alert"]')).toBeNull();
  await slow.give({ body: locked });
  expect(place.querySelector('[role="alert"]')?.textContent).toBe(t("locked.still"));
  expect(calls).toHaveLength(2);
});
