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
});

test("the choice lasts for the session", async () => {
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages() });
  await press(place, "Simple mode");
  await vi.dynamicImportSettled();
  const again = await openApp(location.pathname, { body: at("fields") }, { body: pages() });
  await vi.dynamicImportSettled();
  expect(again.place.querySelector(".card input")).toBeTruthy();
});

test("a conflict opens the revised document in page view", async () => {
  const body = pages([{ ...field("Town"), required: false }]);
  const { place } = await openApp("/s/t", opened(at("fields")), { body },
    { status: 409, body: { error: "conflict" } }, { body: { ...pages([field("Other")]), revision: "r2" } });
  await press(place, "Simple mode");
  await vi.dynamicImportSettled();
  await press(place, "Finish");
  await vi.dynamicImportSettled();
  expect(place.textContent).toMatch(/changed/i);
  expect(place.querySelector('.sheet [data-field="Other"]')).toBeTruthy();
});

test("the counter follows cards including optional fields", async () => {
  const body = pages([field("Town"), { ...field("Region"), required: false }]);
  const { place } = await openApp("/s/t", opened(at("fields")), { body });
  await press(place, "Simple mode");
  await vi.dynamicImportSettled();
  await press(place, "Next");
  expect(place.querySelector(".bar")?.textContent).toContain("Field 2 of 2");
  await press(place, "Back");
  expect(place.querySelector(".bar")?.textContent).toContain("Field 1 of 2");
});

test("each radio has its own page and document", async () => {
  const group = field("Color", "radioGroup");
  group.places[0].option = "1";
  group.places[0].text = "blue";
  group.places.push({ ...group.places[0], document: 8, page: 2, option: "2", text: "green" });
  const body = pages([group]);
  body.documents.push({ ...pages([], 2).documents[0], id: 8, name: "extra.pdf" });
  const { place } = await openApp("/s/t", opened(at("fields")), { body });
  await press(place, "Simple mode");
  await vi.dynamicImportSettled();
  const green = place.querySelector('[value="2"]')!;
  expect(green.getAttribute("aria-label")).toContain("extra.pdf, page 2");
  expect(green.closest("label")?.textContent?.trim()).toBe("green");
});

test("another session starts in page view in the same tab", async () => {
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages() });
  await press(place, "Simple mode");
  await vi.dynamicImportSettled();
  const other = await openApp(location.pathname.slice(0, -1) + "2", { body: at("fields") }, { body: pages() });
  await vi.dynamicImportSettled();
  expect(other.place.querySelector(".sheet")).toBeTruthy();
});

test.each(["Simple mode", "Sign"])("retry %s after a lost download", async action => {
  const path = action === "Sign" ? "../adopt/Adopt.vue" : "./SimpleMode.vue";
  vi.doMock(path, () => { throw new Error("offline"); });
  try {
    const { place } = await openApp("/s/t", opened(at("fields")), { body: pages([field("mark", "signHere")]) });
    await press(place, action);
    await vi.dynamicImportSettled();
    expect(place.textContent).toContain("no connection");
    expect(place.querySelector(".sheet")).toBeTruthy();
    vi.doUnmock(path);
    await press(place, action);
    await vi.dynamicImportSettled();
    expect(place.querySelector(action === "Sign" ? "dialog" : ".card")).toBeTruthy();
  } finally {
    vi.doUnmock(path);
  }
});

test("a conflict still shows the document if removing the stored choice fails", async () => {
  const body = pages([{ ...field("Town"), required: false }]);
  const { place } = await openApp("/s/t", opened(at("fields")), { body },
    { status: 409, body: { error: "conflict" } }, { body: { ...body, revision: "r2" } });
  await press(place, "Simple mode");
  await vi.dynamicImportSettled();
  const choice = sessionStorage.getItem("simpleMode");
  vi.stubGlobal("sessionStorage", { getItem: () => choice, removeItem() { throw new Error(); } });
  await press(place, "Finish");
  await vi.dynamicImportSettled();
  vi.unstubAllGlobals();
  expect(place.querySelector(".sheet")).toBeTruthy();
});
