import { afterEach, expect, test, vi } from "vitest";
import { at, field, fill, openApp, opened, pages, press, settle } from "../test/server.ts";

afterEach(() => sessionStorage.removeItem("simpleMode"));
test("one field at a time at 320 CSS px, Back and Next keep values, Show in document focuses it", async () => {
  vi.stubGlobal("innerWidth", 320);
  const body = pages([field("Town"), field("Region", "text", 200)]);
  const { place } = await openApp("/s/t", opened(at("fields")), { body }, { status: 204 }, { status: 204 });
  await press(place, "Simple mode");
  await vi.dynamicImportSettled();
  const card = () => place.querySelector<HTMLElement>(".card")!;
  const input = () => card().querySelector("input")!;
  expect(card().querySelectorAll("input")).toHaveLength(1);
  expect(card().textContent).toMatch(/Town.*lease.pdf, page 1/);
  input().focus();
  await fill(input(), "A");
  await press(place, "Next");
  expect(card().textContent).toContain("Region");
  await fill(input(), "B");
  await press(place, "Back");
  expect(input().value).toBe("A");
  await press(place, "Next");
  expect(input().value).toBe("B");
  await press(place, "Show in document");
  await settle();
  expect(document.activeElement).toBe(place.querySelector('[data-field="Region"] input'));
  await press(place, "Simple mode");
  await vi.dynamicImportSettled();
  expect(input().value).toBe("B");
}, 120000);

test("the choice lasts for the session", async () => {
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages() });
  await press(place, "Simple mode");
  await vi.dynamicImportSettled();
  const again = await openApp(location.pathname, { body: at("fields") }, { body: pages() });
  await vi.dynamicImportSettled();
  expect(again.place.querySelector(".card input")).toBeTruthy();
}, 120000);
