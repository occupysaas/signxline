import { expect, test, vi } from "vitest";
import { at, field, openApp, opened, pages, press, SESSION } from "../test/server.ts";

test.each([[1, 480], [2, 960], [3, 1600]])("far pages have no image and the image fits the screen at %sx", async (ratio, width) => {
  vi.stubGlobal("innerWidth", 390);
  vi.stubGlobal("devicePixelRatio", ratio);
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body: pages([], 200) });
  expect(place.querySelectorAll("h2")).toHaveLength(200);
  expect(place.querySelectorAll("img").length).toBeLessThanOrEqual(7);
  expect(place.querySelector("img")?.getAttribute("src")).toBe(`${SESSION}/documents/7/pages/1/image?width=${width}`);
  expect(calls).toHaveLength(2);
});

test("targets are 24 px even when adjacent marks are 6 px", async () => {
  vi.stubGlobal("innerWidth", 390);
  const fields = [40, 52].map(x => {
    const one = field(String(x), "checkbox", x);
    Object.assign(one.places[0], { width: 12, height: 12 });
    return one;
  });
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages(fields) });
  const [a, b] = [...place.querySelectorAll<HTMLElement>(".target")].map(el => el.style);
  expect([a.width, a.height, b.width, b.height]).toEqual(Array(4).fill("24px"));
  expect(Math.max(Math.abs(parseFloat(a.left) - parseFloat(b.left)),
    Math.abs(parseFloat(a.top) - parseFloat(b.top)))).toBeGreaterThanOrEqual(24);
});

test("read_only can leave and makes no statement about a signature", async () => {
  const redirect = "https://back.example/?event=viewing_complete";
  const { place, calls, replace } = await openApp("/signing/view/t", opened(at("read_only")),
    { body: pages() }, { body: { redirect } });
  expect(place.querySelector("input")?.readOnly).toBe(true);
  expect(place.textContent).not.toMatch(/nothing has been signed|finish|decline/i);
  await press(place, "Close");
  expect(calls[2].path).toBe(SESSION + "/later");
  expect(replace).toHaveBeenCalledWith(redirect);
});

test("measure the column before requesting an image, even on a wide screen", async () => {
  vi.stubGlobal("innerWidth", 1400);
  vi.stubGlobal("devicePixelRatio", 1);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(928);
  const requests: string[] = [];
  const ImageElement = window.Image;
  vi.stubGlobal("Image", class extends ImageElement {
    override set src(value: string) {
      requests.push(value);
      super.src = value;
    }
  });
  await openApp("/s/t", opened(at("fields")), { body: pages() });
  expect(requests).toEqual([SESSION + "/documents/7/pages/1/image?width=960"]);
});

test("Next brings a far page into the window and drops the first image", async () => {
  const far = field("End");
  far.places[0].page = 200;
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages([far], 200) });
  await press(place, "Next");
  expect(place.querySelector('[data-page="0"] img')).toBeNull();
  expect(place.querySelector('[data-page="199"] img')).toBeTruthy();
  expect(place.querySelectorAll("img").length).toBeLessThanOrEqual(7);
  expect(document.activeElement).toBe(place.querySelector("input"));
});

test("the hit areas still contain their original check marks", async () => {
  vi.stubGlobal("innerWidth", 390);
  const fields = [80, 92].map(x => {
    const one = field(String(x), "checkbox", x);
    Object.assign(one.places[0], { width: 12, height: 12 });
    return one;
  });
  const { place } = await openApp("/s/t", opened(at("fields")), { body: pages(fields) });
  const boxes = place.querySelectorAll<HTMLElement>(".target");
  for (const [i, mark] of [40, 46].entries()) {
    const left = parseFloat(boxes[i].style.left);
    expect(left).toBeLessThanOrEqual(mark);
    expect(left + 24).toBeGreaterThanOrEqual(mark + 6);
  }
});
