import { expect, test } from "vitest";
import { at, field, fill, held, openApp, opened, pages, press, refused, settle } from "../test/server.ts";

test.each(["Finish", "Finish later"])("%s waits for saving and explains a failure", async (action) => {
  const save = held();
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body: pages() },
    save.answer, { status: 204 }, { body: at("done") });
  await press(place, "Next");
  expect(document.activeElement).toBe(place.querySelector("input"));
  await fill(place.querySelector("input")!, "here");
  await press(place, action);
  expect(calls).toHaveLength(3);
  await save.give("offline");
  expect(calls).toHaveLength(3);
  expect(place.textContent).toMatch(/not saved/i);
  await press(place, action);
  await settle();
  expect(calls[4].path).toMatch(action === "Finish" ? /\/finish$/ : /\/later$/);
  if (action === "Finish") expect(calls[4].body).toEqual({ revision: "r1", values: { Town: "here" } });
});

test("a new revision must be shown before another Finish", async () => {
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages([]) },
    refused(409, "conflict"), { body: pages([field("Other")]) });
  await press(place, "Finish");
  expect(place.querySelector("input")?.getAttribute("aria-label")).toContain("Other");
  expect(place.textContent).toMatch(/changed/i);
});

test("focus alone never says Saved and a refusal names the field", async () => {
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages() },
    refused(422, "invalid_value"));
  await press(place, "Next");
  expect(place.textContent).not.toContain("Saved");
  const input = place.querySelector("input")!;
  await fill(input, "here");
  input.blur();
  await settle();
  expect(place.querySelector(".error")?.textContent).toContain("Town");
  expect(input.getAttribute("aria-invalid")).toBe("true");
});

test("Finish includes an unchecked option and the displayed revision", async () => {
  const body = pages([{ ...field("Agree", "checkbox"), required: false }]);
  body.revision = "updated";
  body.values.Agree.value = false;
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body }, opened(at("done")));
  await press(place, "Finish");
  expect.soft(calls[2].body).toMatchObject({ revision: "updated" });
  expect(calls[2].body).toMatchObject({ values: { Agree: false } });
});

test("Finish focuses the field named by the server", async () => {
  const body = pages([field("Town"), field("County", "text", 200)]);
  body.values.Town.value = body.values.County.value = "here";
  const { place } = await openApp("/s/t", opened(at("fields")), { body },
    refused(422, "invalid_value", { fields: ["County"] }));
  await press(place, "Finish");
  expect(document.activeElement).toBe(place.querySelector('[data-field="County"] input'));
});

test("typing keeps the unsaved warning quiet", async () => {
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages() });
  const input = place.querySelector("input")!;
  input.focus();
  await fill(input, "here");
  expect(place.querySelector(".bar")?.textContent).not.toMatch(/not saved/i);
});
