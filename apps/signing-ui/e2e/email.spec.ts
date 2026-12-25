import { test, expect, button, sign, done, audit } from "./fixtures";

test("delivery waits for the second signer to continue", async ({ page, server }) => {
  const envelope = await server.send({ count: 2 });
  for (const number of [1, 2]) {
    await page.goto(await envelope.mail(number));
    await button(page, "I agree").click();
    await expect(button(page, "Continue")).toBeVisible();
    expect(await envelope.status()).toBe("sent");
    await button(page, "Continue").click();
    await expect(sign(page)).toBeVisible();
    expect(await envelope.status()).toBe(number === 1 ? "sent" : "delivered");
    await sign(page).click();
    await page.getByLabel("Your name").fill("Test Signer");
    await button(page, "Adopt").click();
    await button(page, "Finish").click();
    await done(page);
  }
});

for (const lock of [false, true]) {
  test(lock ? "five wrong codes lock the signer" : "correct a wrong code", async ({ page, server }) => {
    const envelope = await server.send({ accessCode: "Sample123" });
    await page.goto(await envelope.mail());
    const code = page.getByLabel("Access code", { exact: true });
    await expect(code).toBeVisible();
    await audit(page);
    for (let attempt = 1; attempt <= (lock ? 5 : 2); attempt++) {
      await code.fill(!lock && attempt === 2 ? "Sample123" : "incorrect");
      const response = page.waitForResponse(r => r.url().endsWith("/access-code"));
      await button(page, "Continue").click();
      await response;
      if (attempt === 1) {
        await expect(page.getByRole("alert")).toContainText("isn’t right");
        await audit(page);
      }
    }
    if (lock) {
      await expect(page.getByRole("heading", { name: "Too many wrong codes" })).toBeVisible();
      await expect(code).toHaveCount(0);
      await audit(page);
    } else {
      await expect(button(page, "I agree")).toBeVisible();
    }
  });
}
