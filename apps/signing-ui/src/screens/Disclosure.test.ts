import { expect, test } from "vitest";

import { t } from "../strings.ts";
import { SESSION, at, fill, held, openApp, opened, press, refused } from "../test/server.ts";

const text = { language: "de-AT", company: "Example Homes", text: "Erstens.\n\nZweitens.", hash: "h1" };
const shown = (place: HTMLElement) => place.querySelector("[lang]");
const alert = (place: HTMLElement) => place.querySelector('[role="alert"]')?.textContent;

test("the text is shown in its language, and what is accepted is its hash", async () => {
  const { place, calls } = await openApp("/s/t", opened(at("disclosure")), { body: text }, { body: at("overview") });
  expect(shown(place)?.getAttribute("lang")).toBe("de-AT");
  expect(shown(place)?.textContent).toBe(text.text);
  expect(place.textContent).toContain("Example Homes");
  await press(place, t("disclosure.accept"));
  expect(calls[2]).toMatchObject({ method: "POST", path: `${SESSION}/disclosure`, body: { hash: "h1" } });
  expect(place.querySelector("h1")?.textContent).toBe(t("overview.title"));
});

test("nothing can be accepted before the text is there", async () => {
  const { place } = await openApp("/s/t", opened(at("disclosure")), "offline", { body: text });
  expect(alert(place)).toBe(t("error.offline"));
  expect(place.textContent).not.toContain(t("disclosure.accept"));
  await press(place, t("retry"));
  expect(shown(place)?.textContent).toBe(text.text);
  expect(alert(place)).toBeUndefined();
});

test("a text that has changed is shown anew before it can be accepted", async () => {
  const { place, calls } = await openApp(
    "/s/t",
    opened(at("disclosure")),
    { body: text },
    refused(409, "conflict"),
    { body: { ...text, text: "Neu.", hash: "h2" } },
    { body: at("overview") },
  );
  await press(place, t("disclosure.accept"));
  expect(shown(place)?.textContent).toBe("Neu.");
  expect(alert(place)).toBe(t("disclosure.changed"));
  // Back to the start of the text.
  expect(document.activeElement).toBe(place.querySelector("h1"));
  await press(place, t("disclosure.accept"));
  expect(calls[4].body).toEqual({ hash: "h2" });
});

test("a changed text that can't be loaded can't be accepted by its old hash", async () => {
  const { place } = await openApp("/s/t", opened(at("disclosure")), { body: text }, refused(409, "conflict"), "offline");
  await press(place, t("disclosure.accept"));
  expect(shown(place)).toBeNull();
  expect(place.textContent).not.toContain(t("disclosure.accept"));
  expect(alert(place)).toBe(t("error.offline"));
});

test("accepting that fails keeps the text", async () => {
  const { place } = await openApp("/s/t", opened(at("disclosure")), { body: text }, { status: 500 });
  await press(place, t("disclosure.accept"));
  expect(alert(place)).toBe(t("error.fault"));
  expect(shown(place)?.textContent).toBe(text.text);
});

test("a changed text is told also when it comes at the second try", async () => {
  const { place } = await openApp(
    "/s/t",
    opened(at("disclosure")),
    ...[{ body: text }, refused(409, "conflict"), "offline" as const, { body: { ...text, hash: "h2" } }],
  );
  await press(place, t("disclosure.accept"));
  await press(place, t("retry"));
  expect(alert(place)).toBe(t("disclosure.changed"));
});

test("one can decline or leave while the text is loading", async () => {
  const slow = held();
  const { place, calls } = await openApp("/s/t", opened(at("disclosure")), slow.answer, "offline", { body: at("declined") });
  await press(place, t("later"));
  expect(calls[2].path).toBe(`${SESSION}/later`);
  await press(place, t("decline"));
  await fill(place.querySelector("textarea")!, "No");
  await press(place, t("decline.send"));
  expect(place.querySelector("h1")?.textContent).toBe(t("declined.title"));
  // The text's own answer comes too late to matter.
  await slow.give(refused(401, "session_over"));
  expect(place.querySelector("h1")?.textContent).toBe(t("declined.title"));
});

test("a text that was accepted elsewhere leads to the next step", async () => {
  const { place } = await openApp("/s/t", opened(at("disclosure")), refused(409, "wrong_step"), { body: at("overview") });
  expect(place.querySelector("h1")?.textContent).toBe(t("overview.title"));
});
