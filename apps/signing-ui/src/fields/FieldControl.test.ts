import { afterEach, vi, expect, test } from "vitest";
import { at, field, press, settle, openApp, opened, pages, fill } from "../test/server.ts";

afterEach(() => sessionStorage.removeItem("simpleMode"));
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
  if (kind === "radioGroup") one.options = ["yes"];
  if (kind === "list") one.options = [{ text: "Yes", value: "yes" }];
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

test("a signed text has the lines and the size of the PDF, scaled with the page", async () => {
  const one = { ...field("Terms", "text"), lines: ["first", "second"], size: 12 };
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages([one]) });
  const text = place.querySelector<HTMLElement>("output[aria-label*='lease.pdf']")!;
  expect(text.textContent).toBe("first\nsecond");
  expect(text.getAttribute("style")).toContain("calc(12 * var(--point))");
  const target = text.closest<HTMLElement>(".target")!;
  const { width } = one.places[0];
  expect(parseFloat(target.style.getPropertyValue("--point")))
    .toBeCloseTo(parseFloat(target.style.width) / width);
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
  group.places = group.options.map((option, i) => ({ ...group.places[0], option, text: ["Red", "Blue"][i], page: i + 1 }));
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body: pages([group], 2) }, { status: 204 });
  const [first, second] = place.querySelectorAll("input");
  expect(first.name).toBe(second.name);
  expect(second.getAttribute("aria-label")).toContain("page 2");
  expect(second.getAttribute("aria-label")).toMatch(/, Blue$/);
  second.focus();
  second.click();
  second.blur();
  expect(calls[2].path).toMatch(/values\/Choice$/);
  expect(calls[2].body).toEqual({ seq: 5, value: "B" });
});

test("radio buttons without a name of their own can be told apart", async () => {
  const group = field("Choice", "radioGroup");
  group.options = ["1", "2", "3", "4"];
  const names = ["", "Same", "Same", "Other"];
  group.places = names.map((text, i) => ({ ...group.places[0], option: String(i + 1), text }));
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages([group]) });
  const said = [...place.querySelectorAll("input")].map(input => input.getAttribute("aria-label")!.split(", ").pop());
  expect(said).toEqual(["Option 1", "Same (option 2)", "Same (option 3)", "Other"]);
});

test.each(["signHere", "initialHere"])("the name begins with the visible action for %s", async kind => {
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages([field("A", kind)]) });
  const button = place.querySelector(".target button")!;
  expect(button.getAttribute("aria-label")?.startsWith(button.textContent!)).toBe(true);
});

test.each(["checkbox", "radioGroup", "list"])("%s saves on change without focus", async kind => {
  const one = field("A", kind);
  one.places[0].option = "yes";
  one.options = kind === "list" ? [{ text: "None", value: "" }] : ["yes"];
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body: pages([one]) }, { status: 204 });
  if (kind === "list") {
    const select = place.querySelector("select")!;
    expect.soft(select.options[1].textContent).toBe("None");
    select.selectedIndex = 1;
    select.dispatchEvent(new Event("change"));
  } else place.querySelector("input")!.click();
  expect(calls[2]?.body).toMatchObject({ value: kind === "list" ? "" : kind === "checkbox" ? true : "yes" });
  await settle();
  expect(place.querySelector(".bar")?.textContent).toContain("Finish");
});

test.each(["date", "list", "radioGroup"])("an optional invalid %s prefill is visible and Next finds it", async kind => {
  const one = field("A", kind);
  one.required = false;
  one.places[0].option = "yes";
  if (kind === "list") one.options = [{ text: "Yes", value: "yes" }];
  if (kind === "radioGroup") one.options = ["yes"];
  const body = pages([one]);
  body.values.A.value = "unexpected";
  const { place } = await openApp("/s/t", opened(at("fields")), { body });
  expect(place.textContent).toContain("unexpected");
  await press(place, "Next");
  expect(document.activeElement?.getAttribute("aria-invalid")).toBe("true");
  expect(place.textContent).toMatch(/enter.*again/i);
});

test("locked date text and multiline text survive in both views", async () => {
  const body = pages([{ ...field("Day", "date"), locked: true }, field("Text", "text", 200)]);
  body.values.Day.value = "next Tuesday";
  body.values.Text.value = "a\nb";
  const { place } = await openApp("/s/t", opened(at("fields")), { body });
  expect(place.querySelector("output")?.textContent).toBe("next Tuesday");
  expect(place.querySelector("textarea")?.value).toBe("a\nb");
  await press(place, "Simple mode");
  await vi.dynamicImportSettled();
  expect(place.querySelector("output")?.textContent).toBe("next Tuesday");
  await press(place, "Next");
  expect(place.querySelector("textarea")?.value).toBe("a\nb");
});

test.each([false, true])("partial date never saves as empty, simple %s", async simple => {
  const body = pages([{ ...field("Day", "date"), required: false }]);
  body.values.Day.value = "1/5/2027";
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body });
  if (simple) {
    await press(place, "Simple mode");
    await vi.dynamicImportSettled();
  }
  expect.soft(place.textContent).toContain("1/5/2027");
  await press(place, "Next");
  expect(document.activeElement).toBe(place.querySelector("input"));
  const date = place.querySelector("input")!;
  await fill(date, "2027-01-05");
  Object.defineProperty(date, "validity", { value: { badInput: true } });
  await fill(date, "");
  date.dispatchEvent(new Event("blur"));
  await settle();
  expect(calls).toHaveLength(2);
  expect(date.getAttribute("aria-invalid")).toBe("true");
  expect(place.textContent).toMatch(/enter.*again/i);
});

test.each([false, true])("blur catches partial entry without input, simple %s", async simple => {
  const body = pages([{ ...field("Day", "date"), required: false }]);
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body });
  if (simple) {
    await press(place, "Simple mode");
    await vi.dynamicImportSettled();
  }
  const date = place.querySelector("input")!;
  Object.defineProperty(date, "validity", { value: { badInput: true } });
  date.dispatchEvent(new Event("blur"));
  await settle();
  expect(date.getAttribute("aria-invalid")).toBe("true");
  expect(place.querySelector(".bar")?.textContent).toContain("Next");
  expect(calls).toHaveLength(2);
});

test.each([false, true])("blur saves the last cleared date part, simple %s", async simple => {
  const body = pages([{ ...field("Day", "date"), required: false }]);
  body.values.Day.value = "01/05/2027";
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body }, { status: 204 });
  if (simple) {
    await press(place, "Simple mode");
    await vi.dynamicImportSettled();
  }
  const date = place.querySelector("input")!;
  expect(date.value).toBe("2027-01-05");
  const validity = { badInput: true };
  Object.defineProperty(date, "validity", { value: validity });
  await fill(date, "");
  validity.badInput = false;
  date.dispatchEvent(new Event("blur"));
  await settle();
  expect(calls[2]?.body).toMatchObject({ value: null });
  expect(place.querySelector(".bar")?.textContent).toContain("Finish");
});

test.each([false, true])("failed checkbox save is visible while focused, simple %s", async simple => {
  vi.useFakeTimers();
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages([field("Agree", "checkbox")]) }, "offline");
  if (simple) {
    await press(place, "Simple mode");
    await vi.dynamicImportSettled();
  }
  const box = place.querySelector("input")!;
  box.focus();
  await settle();
  box.click();
  await settle();
  expect(document.activeElement).toBe(box);
  expect(place.querySelector(".bar")?.textContent).toContain("Changes not saved for Agree");
});

test("a small locked list shows its full label once in each view", async () => {
  vi.stubGlobal("innerWidth", 320);
  vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockReturnValue(200);
  const text = "Paying yearly in advance";
  const body = pages([{ ...field("Plan", "list"), locked: true, options: [{ text, value: "year" }] }]);
  body.values.Plan.value = "year";
  const { place } = await openApp("/s/t", opened(at("fields")), { body });
  expect(place.querySelector(".target .more")).toBeTruthy();
  place.querySelector("output")!.focus();
  await settle();
  expect(place.querySelector(".target")?.textContent?.split(text)).toHaveLength(2);
  await press(place, "Simple mode");
  await vi.dynamicImportSettled();
  expect(place.querySelector(".card")?.textContent?.split(text)).toHaveLength(2);
});

test("blur alone preserves an unreadable stored date", async () => {
  const body = pages([field("Day", "date")]);
  body.values.Day.value = "next Tuesday";
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body });
  place.querySelector("input")!.dispatchEvent(new Event("blur"));
  await settle();
  expect(calls).toHaveLength(2);
  expect(place.textContent).toContain("next Tuesday");
});

test("overflow uses both measured dimensions", async () => {
  const { clipped } = await import("./layout.ts");
  expect(clipped(100, 10, 100, 10)).toBe(false);
  expect(clipped(100, 10, 101, 10)).toBe(true);
  expect(clipped(100, 10, 100, 11)).toBe(true);
});

test("a clipped date hint gets a marker", async () => {
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(60);
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages([field("When", "dateSigned")]) });
  expect(place.querySelector(".target .more")).toBeTruthy();
});

test("finish names cleared answers", async () => {
  const body = pages([{ ...field("Town"), required: false }]);
  body.values.Town.value = "old";
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body }, { status: 204 }, { body: at("done") });
  await fill(place.querySelector("input")!, "");
  await press(place, "Finish");
  expect(calls.at(-1)?.body).toMatchObject({ values: { Town: null } });
});

test("numerical fields show the currency and localized range and check inclusive bounds", async () => {
  const { default: amount } = await import("./examples/numerical.json");
  const one = { ...amount, numerical: { ...amount.numerical, min: "1.25", max: "2.50", locale: "fr" } };
  const body = pages([one]);
  body.documents[0].id = 1;
  const { place } = await openApp("/s/t", opened(at("fields")), { body });
  const input = place.querySelector("input")!;
  input.focus();
  await settle();
  expect.soft(place.textContent).toMatch(/USD.*1,25.*2,50/);
  for (const value of ["1.24", "2.51", "1.25", "2.50"]) {
    await fill(input, value);
    expect.soft(input.hasAttribute("aria-invalid")).toBe(Number(value) < 1.25 || Number(value) > 2.5);
  }
});

test("a native list can hide its selected label without reporting scroll overflow", async () => {
  const one = field("Plan", "list");
  one.options = [{ text: "Paying yearly in advance", value: "year" }];
  const body = pages([one]);
  body.values.Plan.value = "year";
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(function(this: HTMLElement) {
    return this.tagName === "SELECT" && this.style.width === "max-content" ? 220 : 40;
  });
  const { place } = await openApp("/s/t", opened(at("fields")), { body });
  expect(place.querySelector(".target .more")).toBeTruthy();
});

test("a date that is cut has the sign, and one that only reports more height has none", async () => {
  const body = pages([field("Day", "date")]);
  body.values.Day.value = "01/05/2027";
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(17);
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(19);
  let needed = 40;
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockImplementation(function(this: HTMLElement) {
    return this.style.width === "max-content" ? needed : 60;
  });
  const fits = await openApp("/s/t", opened(at("fields")), { body });
  expect.soft(fits.place.querySelector(".target .more")).toBeNull();
  needed = 90;
  const cut = await openApp("/s/t", opened(at("fields")), { body });
  expect(cut.place.querySelector(".target .more")).toBeTruthy();
});

test("the server examples render every place in the document", async () => {
  const examples = import.meta.glob<import("../api.ts").Field>("./examples/*.json", { eager: true, import: "default" });
  const fields = Object.values(examples);
  expect(fields).toHaveLength(18);
  const body = pages(fields);
  body.documents[0].id = 1;
  const { place } = await openApp("/s/t", opened(at("fields")), { body });
  for (const one of fields) {
    expect(place.querySelectorAll(`[data-field="${one.id}"]`)).toHaveLength(one.places.length);
  }
});
