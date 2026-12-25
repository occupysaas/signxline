import { expect, test } from "vitest";
import { at, field, openApp, opened, pages, fill } from "../test/server.ts";

test.each([
  ["signHere", "button", "button"], ["initialHere", "button", "button"],
  ["dateSigned", "output"], ["note", "output"],
  ["fullName", "input", "text", "text", "name"],
  ["firstName", "input", "text", "text", "given-name"],
  ["lastName", "input", "text", "text", "family-name"],
  ["emailAddress", "input", "email", "email", "email"],
  ["company", "input", "text", "text", "organization"],
  ["title", "input", "text", "text", "organization-title"],
  ["text", "input", "text", "text", "off"],
  ["email", "input", "email", "email", "email"],
  ["number", "input", "text", "decimal", "off"],
  ["numerical", "input", "text", "decimal", "off"],
  ["date", "input", "date", "numeric", "off"],
  ["checkbox", "input", "checkbox"], ["radioGroup", "input", "radio"],
  ["list", "select", undefined, undefined, "off"],
])("every kind has a control – %s", async (kind, element, type?: string, mode?: string, complete?: string) => {
  const one = field("A", kind);
  if (kind === "radioGroup") one.places[0].option = "yes";
  if (kind === "radioGroup" || kind === "list") one.options = ["yes"];
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages([one]) });
  const control = place.querySelector(`${element}[aria-label*="lease.pdf"]`)!;
  expect(control).toBeTruthy();
  expect(control.getAttribute("aria-label")).toMatch(/A.*page 1/i);
  expect(control.getAttribute("type")).toBe(type ?? null);
  expect(control.getAttribute("inputmode")).toBe(mode ?? null);
  expect(control.getAttribute("autocomplete")).toBe(complete ?? null);
  if (["fullName", "firstName", "lastName", "emailAddress"].includes(kind)) {
    expect(control.hasAttribute("readonly")).toBe(true);
  }
});

test("checks while typing and dates travel in the server's format", async () => {
  const { place, calls } = await openApp("/s/t", opened(at("fields")),
    { body: pages([field("Cost", "number"), field("Day", "date", 300)]) }, { status: 204 });
  const [cost, day] = place.querySelectorAll("input");
  await fill(cost, "1e3");
  expect(cost.getAttribute("aria-invalid")).toBe("true");
  expect(place.querySelector(".error")?.textContent).toContain("Cost");
  await fill(day, "2028-02-29");
  day.dispatchEvent(new Event("blur"));
  expect(calls[2].body).toEqual({ seq: 5, value: "02/29/2028" });
});

test("a radio group spans pages and saves once under its own id", async () => {
  const group = field("Choice", "radioGroup");
  group.options = ["A", "B"];
  group.places = group.options.map((option, i) => ({ ...group.places[0], option, page: i + 1 }));
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body: pages([group], 2) }, { status: 204 });
  const [first, second] = place.querySelectorAll("input");
  expect(first.name).toBe(second.name);
  expect(second.getAttribute("aria-label")).toContain("page 2");
  second.focus();
  second.click();
  second.blur();
  expect(calls[2].path).toMatch(/values\/Choice$/);
  expect(calls[2].body).toEqual({ seq: 5, value: "B" });
});
