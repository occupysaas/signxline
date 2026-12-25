import { test, expect, button, sign, done, review, audit } from "./fixtures";

test("first paint with fields and image is usable", async ({ page, server }) => {
  await page.goto(await (await server.send({ text: true })).mail());
  // Capture the hit target at the mark. A locator tap would retry and
  // could hide a field that only became usable later.
  await page.evaluate(() => {
    const observer = new PerformanceObserver(list => {
      if (!list.getEntriesByName("usable").length) return;
      observer.disconnect();
      const image = document.querySelector<HTMLImageElement>(".picture img");
      const input = document.querySelector(".sheet input, .sheet textarea");
      const field = input?.closest("[data-field]")?.getBoundingClientRect();
      if (!image?.naturalWidth || !field || document.querySelectorAll(".sheet [data-field]").length !== 2) {
        document.body.dataset.ready = "missing image or fields";
        return;
      }
      const rect = image.getBoundingClientRect();
      const x = field.x + field.width / 2;
      const y = field.y + field.height / 2;
      const delta = Math.max(Math.abs(field.x - rect.x - 72 * rect.width / 612),
        Math.abs(field.y - rect.y - 120 * rect.height / 792));
      document.body.dataset.ready = JSON.stringify({ x, y, delta, hit: document.elementFromPoint(x, y) === input });
    });
    observer.observe({ entryTypes: ["mark"] });
  });
  await review(page);
  const mark = await page.waitForFunction(() => document.body.dataset.ready);
  const { x, y, delta, hit } = JSON.parse((await mark.jsonValue())!);
  expect(delta).toBeLessThanOrEqual(2);
  expect(hit).toBe(true);
  // The contract stays readable under an empty field.
  await expect(page.getByRole("textbox")).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  await page.touchscreen.tap(x, y);
  await expect(page.getByRole("textbox")).toBeFocused();
});

test("320 CSS pixels, reduced motion and simple mode", async ({ page, server }) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.addInitScript(() => {
    for (const name of ["animationstart", "transitionrun"]) {
      document.addEventListener(name, () => document.body.dataset.motion = "yes");
    }
  });
  const fits = async () => {
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await expect(page.locator("body")).not.toHaveAttribute("data-motion", "yes");
  };
  await page.goto(await (await server.send({ text: true })).mail());
  for (const name of ["I agree", "Continue", "Simple mode"]) {
    await expect(button(page, name)).toBeVisible();
    await fits();
    await button(page, name).click();
  }
  await expect(button(page, "Show in document")).toBeVisible();
  await page.getByRole("textbox").fill("Saved text");
  await fits();
  await audit(page);
  await button(page, "Next").click();
  await sign(page).click();
  await page.getByLabel("Your name").fill("Test Signer");
  await expect(button(page, "Adopt")).toBeEnabled();
  await fits();
  await button(page, "Adopt").click();
  await expect(button(page, "Finish")).toBeVisible();
  await fits();
  await button(page, "Finish").click();
  await done(page);
  await fits();
});
