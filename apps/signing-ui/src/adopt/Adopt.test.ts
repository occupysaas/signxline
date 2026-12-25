import { expect, test, vi } from "vitest";
import { at, field, fill, openApp, opened, pages, press, settle } from "../test/server.ts";

function canvas() {
  const context = {
    clearRect: vi.fn(), beginPath: vi.fn(), arc: vi.fn(), fill: vi.fn(), stroke: vi.fn(),
    moveTo: vi.fn(), lineTo: vi.fn(), quadraticCurveTo: vi.fn(), drawImage: vi.fn(),
    fillText: vi.fn(), measureText: () => ({ width: 300 }),
    getImageData: (_x: number, _y: number, w: number, h: number) =>
      ({ data: new Uint8ClampedArray(w * h * 4).fill(80), width: w, height: h }),
    putImageData: vi.fn(),
  };
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(context as never);
  vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation(function(this: HTMLCanvasElement, done) {
    expect(this.width).toBeLessThanOrEqual(1600);
    expect(this.height).toBeLessThanOrEqual(600);
    done(new Blob(["ink"], { type: "image/png" }));
  });
  return context;
}

async function start() {
  const context = canvas();
  const { place, calls } = await openApp("/s/t", opened(at("fields")),
    { body: pages(["a","b"].map(id => field(id, "signHere"))) },
    { status: 201, body: { id: "one" } }, { status: 204 }, { status: 204 },
    { status: 201, body: { id: "two" } }, { status: 204 }, { status: 204 });
  const [a,b] = place.querySelectorAll<HTMLButtonElement>(".target button");
  a.focus();
  a.click();
  await vi.dynamicImportSettled();
  expect(place.querySelector("dialog")).toBeTruthy();
  return { place, calls, a, b, context };
}

test("keyboard only", async () => {
  const { place, calls, a } = await start();
  await press(place, "Type");
  await fill(place.querySelector("dialog input")!, "李小龙");
  const select = place.querySelector("select")!;
  select.value = "serif";
  select.dispatchEvent(new Event("change"));
  await press(place, "Adopt");
  expect(calls[2].path).toContain("/signatures/signature?method=typed&font=serif");
  expect(document.activeElement).toBe(a);
}, 120000);

test("adopted once", async () => {
  const { place, calls, b } = await start();
  for (const name of ["First", "Second"]) {
    await press(place, "Type");
    await fill(place.querySelector("dialog input")!, name);
    await press(place, "Adopt");
    if (name === "First") {
      b.click();
      await settle();
      expect(calls[4].body).toMatchObject({ value: { adopted: "one" } });
      b.click();
      await vi.dynamicImportSettled();
      await press(place, "Change");
    }
  }
  expect([...place.querySelectorAll<HTMLImageElement>(".target img")].map(i => i.src.split("/").pop())).toEqual(["two","two"]);
}, 120000);

test("an empty pad can't be adopted", async () => {
  const { place } = await start();
  await press(place, "Draw");
  const button = [...place.querySelectorAll("button")].find(b => b.textContent === "Adopt")!;
  expect(button.disabled).toBe(true);
  place.querySelector("canvas")!.dispatchEvent(new PointerEvent("pointerdown"));
  await settle();
  expect(button.disabled).toBe(false);
}, 120000);

test("turning the phone keeps the strokes", async () => {
  const { redraw } = await import("./strokes.ts");
  const c = canvas();
  const pad = document.createElement("canvas");
  const points = [[{ x: .5, y: .25, t: 0 }]];
  redraw(pad, points, 358, 200);
  expect(c.arc.mock.lastCall?.slice(0,2)).toEqual([179,89.5]);
  redraw(pad, points, 800, 300);
  expect(c.arc.mock.lastCall?.slice(0,2)).toEqual([400,200]);
}, 120000);

test("a glyph the font lacks", async () => {
  const { choices } = await import("./fonts.ts");
  for (const name of ["Nguyễn","李小龙"]) expect(choices(name, ["Pacifico"])).toEqual(["sans-serif","serif"]);
  expect(choices("Test", ["Pacifico"])).toContain("Pacifico");
}, 120000);

test("background", async () => {
  const { clearBackground, photo } = await import("./image.ts");
  const data = new Uint8ClampedArray([250,249,255,255, 10,20,30,255]);
  expect([...clearBackground({ data } as ImageData).data]).toEqual([250,249,255,0,10,20,30,255]);
  canvas();
  const decode = vi.fn().mockRejectedValueOnce(new Error()).mockResolvedValue({ width: 4000, height: 3000, close() {} });
  vi.stubGlobal("createImageBitmap", decode);
  const png = (w: number) => new File([new Uint8Array([137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82,0,0,w>>8,w,0,0,11,184])],"ink.png");
  await expect(photo({ size: 20000001 } as File)).rejects.toThrow();
  await expect(photo(png(20000))).rejects.toThrow();
  const jpeg = new File([new Uint8Array([255,216,255,224,0,2,255,192,0,17,8,11,184,78,32])], "large.jpg");
  await expect(photo(jpeg)).rejects.toThrow("dimensions");
  expect(decode).not.toHaveBeenCalled();
  await expect(photo(png(4000))).rejects.toThrow();
  expect((await photo(png(4000))).size).toBeLessThanOrEqual(1048576);
}, 120000);

test("an unreadable upload gives a message and leaves Adopt disabled", async () => {
  const { place } = await start();
  await press(place, "Upload");
  const input = place.querySelector("dialog input")!;
  Object.defineProperty(input, "files", { value: [new File(["bad"], "photo.jpg")] });
  input.dispatchEvent(new Event("change"));
  await settle();
  expect(place.querySelector("dialog [role=alert]")?.textContent).toContain("PNG or JPEG");
  expect([...place.querySelectorAll("button")].find(b => b.textContent === "Adopt")?.disabled).toBe(true);
}, 120000);

test("the server's initials are reused without changing signatures", async () => {
  const body = pages([field("a", "initialHere"), field("b", "signHere")]);
  body.adopted = { initials: "short", signature: "long" };
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body }, { status: 204 });
  place.querySelector<HTMLButtonElement>(".target button")!.click();
  await settle();
  expect(calls[2].body).toMatchObject({ value: { adopted: "short" } });
  expect(place.querySelectorAll(".target img")).toHaveLength(1);
}, 120000);
