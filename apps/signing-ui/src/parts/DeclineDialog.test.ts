import { expect, test } from "vitest";

import { t } from "../strings.ts";
import { SESSION, pages, at, fill, held, openApp, opened, press, refused, type Answer } from "../test/server.ts";

async function open(...answers: Answer[]) {
  const app = await openApp("/s/t", opened(at("overview")), ...answers);
  await press(app.place, t("decline"));
  const dialog = app.place.querySelector("dialog")!;
  return { ...app, dialog, field: dialog.querySelector("textarea")! };
}

const described = (field: HTMLElement) =>
  (field.getAttribute("aria-describedby") ?? "")
    .split(" ")
    .map((id) => document.getElementById(id)?.textContent)
    .join(" ");

test("a reason is sent, and the page says that it is declined", async () => {
  const { place, calls, dialog, field } = await open({ body: at("declined") });
  expect(dialog.querySelector(`label[for="${field.id}"]`)?.textContent).toBe(t("decline.label"));
  expect(described(field)).toContain(t("decline.hint"));
  await fill(field, "  Too expensive\n");
  await press(dialog, t("decline.send"));
  expect(calls[1]).toMatchObject({
    method: "POST",
    path: `${SESSION}/decline`,
    body: { reason: "Too expensive" },
  });
  expect(place.querySelector("dialog")).toBeNull();
  expect(place.querySelector("h1")?.textContent).toBe(t("declined.title"));
});

test.each([
  [" ", t("decline.empty")],
  ["x".repeat(1003), t("decline.long", { count: "3" })],
])("a reason that can't be sent is refused at its field", async (reason, words) => {
  const { calls, dialog, field } = await open();
  await fill(field, reason);
  await press(dialog, t("decline.send"));
  expect(calls).toHaveLength(1);
  expect(described(field)).toContain(words);
  expect(field.getAttribute("aria-invalid")).toBe("true");
  expect(document.activeElement).toBe(field);
  expect(field.value).toBe(reason);
});

test("1000 characters may be sent, also those of two units", async () => {
  const { calls, dialog, field } = await open({ body: at("declined") });
  await fill(field, "😀".repeat(1000));
  await press(dialog, t("decline.send"));
  expect(calls).toHaveLength(2);
});

test.each([
  ["offline" as const, t("error.offline")],
  [refused(400, "invalid_value"), t("error.fault")],
])("a decline that fails says so and keeps the reason", async (answer, words) => {
  const { dialog, field } = await open(answer);
  await fill(field, "No");
  await press(dialog, t("decline.send"));
  expect(dialog.querySelector('[role="alert"]')?.textContent).toBe(words);
  expect(field.value).toBe("No");
});

test("the dialog stays open until the answer is there", async () => {
  const slow = held();
  const { place, dialog, field } = await open(slow.answer);
  await fill(field, "No");
  await press(dialog, t("decline.send"));
  await press(dialog, t("back"));
  dialog.dispatchEvent(new Event("cancel", { cancelable: true }));
  await slow.give("offline");
  expect(place.querySelector("dialog")).toBe(dialog);
  expect(dialog.querySelector('[role="alert"]')?.textContent).toBe(t("error.offline"));
  await press(dialog, t("back"));
  expect(place.querySelector("dialog")).toBeNull();
});

test.each([false, true])("declining discards edits without a lost list, redirect %s", async back => {
  const redirect = "https://back.example/declined";
  const { place, replace } = await openApp("/s/t", opened(at("fields")), { body: pages() },
    { body: back ? { redirect } : at("declined") });
  await fill(place.querySelector("input")!, "draft");
  await press(place, t("decline"));
  await fill(place.querySelector("dialog textarea")!, "No");
  await press(place, t("decline.send"));
  if (back) expect(replace).toHaveBeenCalledWith(redirect);
  else expect(place.textContent).toContain(t("declined.title"));
  expect(place.textContent).not.toContain(t("pages.lost"));
});
