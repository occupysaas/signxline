import { readFileSync } from "node:fs";

import { expect, test } from "vitest";
import { createApp, h } from "vue";

import Shell from "./Shell.vue";

function mount(screen: () => unknown) {
  const place = document.createElement("div");
  createApp({ render: () => h(Shell, null, { default: screen }) }).mount(place);
  return place;
}

test("landmarks around the screen", () => {
  const place = mount(() => h("h1", "A screen"));
  expect(place.querySelectorAll("header")).toHaveLength(1);
  expect(place.querySelectorAll("main")).toHaveLength(1);
  expect(place.querySelector("main")?.textContent).toBe("A screen");
});

test("the page has a language and a title, and can be zoomed", () => {
  const page = new DOMParser().parseFromString(readFileSync("index.html", "utf8"), "text/html");
  expect(page.documentElement.lang).toBe("en");
  expect(page.title).not.toBe("");
  const viewport = page.querySelector('meta[name="viewport"]')?.getAttribute("content");
  expect(viewport).toBe("width=device-width, initial-scale=1");
});
