import { expect, test } from "vitest";
import { at, openApp, opened, pages, press, SESSION } from "../test/server.ts";

test("page text is fetched once on request and a scan is named", async () => {
  const doc = pages([], 2);
  doc.documents[0].pages[1].hasText = false;
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body: doc },
    { body: { text: "<b>lease</b>" } });
  expect(place.textContent).toMatch(/no readable text/i);
  await press(place, "Text of this page");
  expect(calls[2].path).toBe(SESSION + "/documents/7/pages/1/text");
  expect(place.textContent).toContain("<b>lease</b>");
  expect(place.querySelector("b")).toBeNull();
  await press(place, "Text of this page");
  await press(place, "Text of this page");
  expect(calls).toHaveLength(3);
});
