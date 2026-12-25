import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { createApp, type App } from "vue";

import Sample from "./Sample.vue";

const page = {
  name: "A page",
  width: 960,
  height: 1358,
  fields: [{ id: 1, label: "Field 1", left: 8, top: 6, width: 36, height: 2 }],
};

let answer: () => void;
let place: HTMLElement;
let app: App;

beforeEach(() => {
  performance.clearMarks();
  const fields = new Promise((resolve) => {
    answer = () => resolve({ json: async () => page });
  });
  vi.stubGlobal("fetch", () => fields);
  place = document.createElement("div");
  app = createApp(Sample);
  app.mount(place);
});

afterEach(() => {
  app.unmount();
  vi.unstubAllGlobals();
});

const marked = () => performance.getEntriesByName("usable").length;
const later = () => new Promise((resolve) => setTimeout(resolve, 60));

test("usable is marked once the fields and the image are there", async () => {
  await later();
  expect(marked()).toBe(0);

  answer();
  await vi.waitFor(() => expect(place.querySelectorAll("input")).toHaveLength(1));
  await later();
  expect(marked()).toBe(0);

  place.querySelector("img")?.dispatchEvent(new Event("load"));
  // The next paint comes first.
  expect(marked()).toBe(0);
  await vi.waitFor(() => expect(marked()).toBe(1));
});

test("an image that fails marks nothing", async () => {
  answer();
  await vi.waitFor(() => expect(place.querySelectorAll("input")).toHaveLength(1));
  place.querySelector("img")?.dispatchEvent(new Event("error"));
  await later();
  expect(marked()).toBe(0);
});
