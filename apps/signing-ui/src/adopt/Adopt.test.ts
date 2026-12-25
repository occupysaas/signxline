import { expect, test, vi } from "vitest";
import { at, field, fill, openApp, opened, pages, press, settle } from "../test/server.ts";

function canvas() {
  vi.stubGlobal("createImageBitmap", vi.fn(async () => ({ width: 100, height: 50, close() {} })));
  let mark = "";
  const context = {
    font: "", clearRect: vi.fn(), beginPath: vi.fn(), arc: vi.fn(), fill: vi.fn(), stroke: vi.fn(),
    moveTo: vi.fn(), lineTo: vi.fn(), quadraticCurveTo: vi.fn(), drawImage: vi.fn(),
    fillText: vi.fn((text: string) => { mark = text; }), measureText: (text: string) => ({ width: text.length * 120 }),
    getImageData: (_x: number, _y: number, w: number, h: number) =>
      ({ data: new Uint8ClampedArray(w * h * 4).fill(mark === "☃" || mark === "\u{10fffd}" || /\p{Cn}/u.test(mark) ? 90 : 120), width: w, height: h }),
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
  await settle();
  await press(place, "Adopt");
  expect(calls[2].path).toContain("/signatures/signature?method=typed&font=serif");
  expect(document.activeElement).toBe(a);
});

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
});

test("an empty pad can't be adopted", async () => {
  const { place } = await start();
  await press(place, "Draw");
  const button = [...place.querySelectorAll("button")].find(b => b.textContent === "Adopt")!;
  expect(button.disabled).toBe(true);
  place.querySelector("canvas")!.dispatchEvent(new PointerEvent("pointerdown"));
  place.querySelector("canvas")!.dispatchEvent(new PointerEvent("pointerup"));
  await settle();
  expect(button.disabled).toBe(false);
});

test("turning the phone keeps the strokes", async () => {
  const { redraw } = await import("./strokes.ts");
  const c = canvas();
  const pad = document.createElement("canvas");
  const points = [[{ x: .5, y: .25, t: 0 }]];
  redraw(pad, points, 358, 200);
  expect(c.arc.mock.lastCall?.slice(0,2)).toEqual([179,89.5]);
  redraw(pad, points, 800, 300);
  expect(c.arc.mock.lastCall?.slice(0,2)).toEqual([400,200]);
});

test("a glyph the font lacks", async () => {
  const { choices } = await import("./fonts.ts");
  for (const name of ["Nguyễn","李小龙"]) expect(choices(name, ["Pacifico"])).toEqual(["sans-serif","serif"]);
  expect(choices("Test", ["Pacifico"])).toContain("Pacifico");
});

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
});

test("an unreadable upload gives a message and leaves Adopt disabled", async () => {
  const { place } = await start();
  await press(place, "Upload");
  const input = place.querySelector("dialog input")!;
  Object.defineProperty(input, "files", { value: [new File(["bad"], "photo.jpg")] });
  input.dispatchEvent(new Event("change"));
  await settle();
  expect(place.querySelector("dialog [role=alert]")?.textContent).toContain("PNG or JPEG");
  expect([...place.querySelectorAll("button")].find(b => b.textContent === "Adopt")?.disabled).toBe(true);
});

test("the server's initials are reused without changing signatures", async () => {
  const body = pages([field("a", "initialHere"), field("b", "signHere")]);
  body.adopted = { initials: "short", signature: "long" };
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body }, { status: 204 });
  place.querySelector<HTMLButtonElement>(".target button")!.click();
  await settle();
  expect(calls[2].body).toMatchObject({ value: { adopted: "short" } });
  expect(place.querySelectorAll(".target img")).toHaveLength(1);
});

test.each(["Type", "Draw", "Upload"])("%s sends exactly the preview PNG", async method => {
  const { place, calls, context } = await start();
  await press(place, method);
  if (method === "Type") {
    await fill(place.querySelector("dialog input")!, "Long enough name");
    expect(context.fillText).toHaveBeenCalledWith("Long enough name", 800, 300);
    expect(parseFloat(context.font)).toBeLessThan(240);
  } else if (method === "Draw") {
    const pad = place.querySelector("canvas")!;
    pad.dispatchEvent(new PointerEvent("pointerdown"));
    pad.dispatchEvent(new PointerEvent("pointerup"));
  } else {
    const input = place.querySelector("dialog input")!;
    const file = new File([new Uint8Array([137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82,0,0,0,20,0,0,0,10])],"raw.png");
    Object.defineProperty(input, "files", { value: [file] });
    input.dispatchEvent(new Event("change"));
    await settle();
    input.dispatchEvent(new Event("change"));
    await Promise.resolve();
    expect(place.querySelector<HTMLButtonElement>("dialog .main")!.disabled).toBe(true);
  }
  await settle();
  const preview = vi.mocked(createImageBitmap).mock.lastCall?.[0];
  expect(preview).toBeInstanceOf(Blob);
  expect(preview).not.toBeInstanceOf(File);
  expect(place.querySelector("dialog canvas[data-preview]:not([hidden])")).toBeTruthy();
  await press(place, "Adopt");
  expect(calls[2].body).toBe(preview);
});

test.each([
  ["W".repeat(135), /shorter/i],
  ["A☃B", /Draw.*Upload/],
  ["\u200b", /visible/i],
] as const)("refuse unusable typed ink %s", async (value, message) => {
  const { place } = await start();
  await fill(place.querySelector("dialog input")!, value);
  expect(place.querySelector("dialog [role=alert]")?.textContent).toMatch(message);
  expect(place.querySelector<HTMLButtonElement>("dialog .main")!.disabled).toBe(true);
});

test("name announces the action and whether the field is signed", async () => {
  const { place, a } = await start();
  expect(a.getAttribute("aria-label")).toMatch(/Sign.*a.*empty/);
  await fill(place.querySelector("dialog input")!, "A");
  await press(place, "Adopt");
  expect(a.getAttribute("aria-label")).toMatch(/Sign.*a.*signed/);
});

test("Change counts and updates only filled editable signatures and focuses the editor", async () => {
  canvas();
  const body = pages(["a", "b", "locked", "empty", "initials"].map(id => ({
    ...field(id, id === "initials" ? "initialHere" : "signHere"), locked: id === "locked",
  })));
  for (const id of ["a","b","locked","initials"]) body.values[id].value = { adopted: id };
  const { place, calls } = await openApp("/s/t", opened(at("fields")), { body },
    { status: 201, body: { id: "new" } }, { status: 204 }, { status: 204 });
  place.querySelector<HTMLButtonElement>(".target button")!.click();
  await vi.dynamicImportSettled();
  expect.soft(place.querySelector("dialog")?.textContent).toContain("2 signature fields");
  await press(place, "Change");
  expect.soft(document.activeElement === place.querySelector("fieldset button")).toBe(true);
  await fill(place.querySelector("dialog input")!, "A");
  await press(place, "Adopt");
  expect(calls.filter(c => c.method === "PUT").map(c => c.path.split("/").pop())).toEqual(["a","b"]);
  expect([...place.querySelectorAll(".target")].map(el => el.querySelector("img")?.src.split("/").pop()))
    .toEqual(["new","new","locked",undefined,"initials"]);
});

test("paper in sun and shadow clears around dark and blue ink before cropping", async () => {
  const { clearBackground, crop, scale } = await import("./image.ts");
  const width = 2000, height = 800;
  const data = new Uint8ClampedArray(width * height * 4);
  for (let i = 0; i < width * height; i++) {
    const paper = [255, 230, 180, 225][Math.floor((i % width) / 500)];
    data.set([paper, paper, paper, 255], 4 * i);
  }
  data.set([10,20,30,255], 4 * (width * 200 + 400));
  data.set([20,40,180,255], 4 * (width * 299 + 1199));
  const image = clearBackground({ data, width, height } as ImageData);
  expect([0,500,1000,1500].map(x => image.data[x * 4 + 3])).toEqual([0,0,0,0]);
  expect(crop(image)).toEqual({ left: 400, top: 200, width: 800, height: 100 });
  expect(scale(800,100)).toEqual([800,100]);
  expect(scale(3200,800)).toEqual([1600,400]);
  expect(scale(800,1600)).toEqual([300,600]);
});

test("missing glyphs are detected even if noncharacters are invisible", async () => {
  const context = canvas();
  const { missingGlyph } = await import("./fonts.ts");
  context.getImageData = () => {
    const char = context.fillText.mock.lastCall?.[0];
    return { width: 1, height: 1, data: new Uint8ClampedArray([0,0,0,char === "\uffff" ? 0 : 255]) };
  };
  expect(missingGlyph("☃", "serif")).toBe(true);
});

test("an older decode cannot replace the latest typed preview", async () => {
  const { place, calls } = await start();
  let finish!: (bitmap: ImageBitmap) => void;
  vi.mocked(createImageBitmap).mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  const input = place.querySelector<HTMLInputElement>("dialog input")!;
  await fill(input, "Old");
  await fill(input, "New");
  const latest = vi.mocked(createImageBitmap).mock.lastCall![0];
  const close = vi.fn();
  finish({ close } as unknown as ImageBitmap);
  await settle();
  expect(close).toHaveBeenCalled();
  await press(place, "Adopt");
  expect(calls[2].body).toBe(latest);
});

test("the pad scales both coordinates by width and repaints on resize", async () => {
  const { place, context } = await start();
  let resize!: () => void;
  const observe = vi.fn();
  vi.stubGlobal("ResizeObserver", class {
    constructor(callback: () => void) { resize = callback; }
    observe = observe;
    disconnect() {}
  });
  vi.stubGlobal("devicePixelRatio", 1);
  await press(place, "Draw");
  const pad = place.querySelector("canvas")!;
  expect(observe).toHaveBeenCalledWith(pad);
  let width = 320;
  Object.defineProperty(pad, "clientWidth", { get: () => width });
  vi.spyOn(pad, "getBoundingClientRect").mockReturnValue(new DOMRect(10, 20, width, 179.2));
  pad.dispatchEvent(new PointerEvent("pointerdown", { clientX: 170, clientY: 100 }));
  expect([pad.width, pad.height]).toEqual([320, 180]);
  expect(context.arc.mock.lastCall?.slice(0, 2)).toEqual([160, 80]);
  width = 640;
  resize();
  expect(context.arc.mock.lastCall?.slice(0, 2)).toEqual([320, 160]);
});

test("a small mark on a large sheet is cut from the original at full resolution", async () => {
  const context = canvas();
  const { toPng } = await import("./image.ts");
  context.getImageData = vi.fn((_x: number, _y: number, width: number, height: number) => {
    const data = new Uint8ClampedArray(width * height * 4).fill(255);
    for (const x of [450, 451, 648, 649]) data.set([0,0,0,255], (width * 12 + x) * 4);
    return { data, width, height };
  });
  await toPng({ width: 2400, height: 1000 } as ImageBitmap, true);
  expect(context.getImageData).toHaveBeenCalledWith(0, 0, 2400, 1000);
  expect(context.drawImage.mock.lastCall?.slice(1)).toEqual([450,12,200,1,0,0,200,1]);
});

test.each(["serif", "sans-serif"])("blank and alternate missing boxes in %s", async face => {
  const context = canvas();
  const { missingGlyph } = await import("./fonts.ts");
  context.getImageData = () => {
    const char = context.fillText.mock.lastCall![0];
    const alpha = char === "\u0378" ? 1 : ["\u{10fffd}", "\ue123"].includes(char) ? 2 : char === "A" ? 3 : 0;
    return { width: 1, height: 1, data: new Uint8ClampedArray([0,0,0,alpha]) };
  };
  expect.soft(missingGlyph("A\ue123", face)).toBe(true);
  expect.soft(missingGlyph("AB", face)).toBe(true);
  expect(missingGlyph("A\u0301\u200d\ufe0f ", face)).toBe(false);
  // Pasted text can hold direction marks and soft hyphens.
  expect(missingGlyph("A\u200e\u00ad", face)).toBe(false);
});

test("faint pencil cannot become a nearly invisible upload", async () => {
  const context = canvas();
  const { toPng } = await import("./image.ts");
  const data = new Uint8ClampedArray(400).fill(230);
  for (let i = 0; i < 100; i++) data[i*4+3] = 255;
  data.set([200,200,200,255]);
  context.getImageData = () => ({ width: 10, height: 10, data });
  await expect(toPng({ width: 10, height: 10 } as ImageBitmap, true)).rejects.toThrow();
});

test("white ink and a few dark specks are no signature", async () => {
  const context = canvas();
  const { toPng } = await import("./image.ts");
  const upload = (pixels: number[][]) => {
    const data = new Uint8ClampedArray(400);
    pixels.forEach((pixel, i) => data.set(pixel, i * 4));
    context.getImageData = () => ({ width: 10, height: 10, data });
    return toPng({ width: 10, height: 10 } as ImageBitmap, true);
  };
  const row = (count: number, pixel: number[]) => Array.from({ length: count }, () => pixel);
  // Made for a dark background: not to be seen on the white of a page.
  await expect.soft(upload(row(30, [255, 255, 255, 255]))).rejects.toThrow();
  // Specks of dust beside strokes that have faded.
  await expect.soft(upload([...row(5, [0, 0, 0, 255]), ...row(60, [90, 90, 90, 40])])).rejects.toThrow();
  await expect.soft(upload([...row(5, [0, 0, 0, 255]), ...row(60, [90, 90, 90, 20])])).rejects.toThrow();
  await expect(upload([...row(20, [110, 160, 235, 255]), ...row(30, [110, 160, 235, 60])])).resolves.toBeTruthy();
});

test("transparent ink retains its opacity with and without paper samples", async () => {
  const { clearBackground } = await import("./image.ts");
  for (const light of [0, 255]) {
    const data = new Uint8ClampedArray(40);
    data.set([128,128,128,255,110,160,235,255,light,light,light,255]);
    const before = data.slice();
    expect(clearBackground({ data } as ImageData).data).toEqual(before);
  }
});

test("a long name fits on two lines in the preview", async () => {
  const { place, context } = await start();
  const name = "María del Carmen Fernández de la Vega Rodríguez";
  await fill(place.querySelector("dialog input")!, name);
  await settle();
  const lines = context.fillText.mock.calls.slice(-2) as unknown as [string, number, number][];
  expect(lines.map(([line]) => line).join(" ")).toBe(name);
  // As far apart as lines of text are.
  const size = parseFloat(context.font);
  expect((lines[1]![2] - lines[0]![2]) / size).toBeCloseTo(1.2);
  expect(place.querySelector("[data-preview]:not([hidden])")).toBeTruthy();
});

test("Upload always reminds the signer to check the whole image", async () => {
  const { place } = await start();
  await press(place, "Upload");
  expect(place.textContent).toContain("Check that your whole signature is here.");
});
