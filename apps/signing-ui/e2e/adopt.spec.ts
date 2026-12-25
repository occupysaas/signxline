import { test, expect, button, review, sign, audit, done } from "./fixtures";

for (const method of ["Type", "Draw", "Upload"]) {
  test(method + " survives reload", async ({ page, server }) => {
    await page.goto(await (await server.send()).mail());
    await review(page);
    await sign(page).click();
    await button(page, method).click();
    if (method === "Type") {
      await page.getByLabel("Your name").fill("Test Signer");
      await expect(page.locator("select option")).toHaveText([
        "Pacifico", "Sacramento", "Yellowtail", "sans-serif", "serif",
      ]);
      await page.locator("select").selectOption({ label: "Pacifico" });
    } else if (method === "Draw") {
      const pad = page.locator("canvas:not([data-preview])");
      await pad.scrollIntoViewIfNeeded();
      const box = (await pad.boundingBox())!;
      await page.mouse.move(box.x + 10, box.y + 10);
      await page.mouse.down();
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2, { steps: 8 });
      await page.mouse.move(box.x + box.width - 10, box.y + 10, { steps: 8 });
      await page.mouse.up();
    } else {
      const data = await page.evaluate(() => {
        const canvas = document.createElement("canvas");
        const pen = canvas.getContext("2d")!;
        pen.lineWidth = 6;
        pen.moveTo(20, 40);
        pen.lineTo(100, 120);
        pen.lineTo(250, 20);
        pen.stroke();
        return canvas.toDataURL().split(",")[1];
      });
      await page.locator("input[type=file]").setInputFiles({
        name: "mark.png", mimeType: "image/png", buffer: Buffer.from(data, "base64"),
      });
    }
    await expect(button(page, "Adopt")).toBeEnabled();
    await audit(page);
    await button(page, "Adopt").click();
    const ink = sign(page).locator("img");
    await expect(page.getByText("Saved", { exact: true })).toBeVisible();
    for (const reload of [false, true]) {
      if (reload) await page.reload();
      await expect(ink).toBeVisible();
      await expect.poll(() => ink.evaluate(image => (image as HTMLImageElement).naturalWidth)).toBeGreaterThan(0);
    }
    await button(page, "Finish").click();
    await done(page);
  });
}
