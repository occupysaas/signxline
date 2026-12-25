import { test, expect, button, review, audit, sign, done } from "./fixtures";

test("finish later saves the field for the original mail link", async ({ page, server }) => {
  const envelope = await server.send({ text: true });
  const link = await envelope.mail();
  await page.goto(link);
  await review(page);
  await page.getByRole("textbox").fill("Draft");
  await button(page, "Finish later").click();
  await expect(page.locator("h1")).toHaveText("You can finish later");
  await audit(page);
  await page.goto(link);
  await expect(page.getByRole("textbox")).toHaveValue("Draft");
  await sign(page).click();
  await page.getByLabel("Your name").fill("Test Signer");
  await button(page, "Adopt").click();
  await button(page, "Finish").click();
  await done(page);
});

test("decline from disclosure", async ({ page, server }) => {
  const envelope = await server.send();
  await page.goto(await envelope.mail());
  await button(page, "Decline").click();
  await page.getByRole("textbox").fill("Terms need revision");
  await audit(page);
  await button(page, "Decline documents").click();
  await expect(page.locator("h1")).toHaveText("These documents were declined");
  expect(await envelope.status()).toBe("declined");
  await audit(page);
});

test("void while signing", async ({ page, server }) => {
  const envelope = await server.send();
  await page.goto(await envelope.mail());
  await review(page);
  await expect(sign(page)).toBeVisible();
  await envelope.void();
  await page.reload();
  await expect(page.locator("h1")).toHaveText("These documents were withdrawn");
  await audit(page);
});

test.describe("one minute session", () => {
  test.use({ idle: 1 });
  test("idle without input", async ({ page, server }) => {
    await page.goto(await (await server.send()).mail());
    await expect(button(page, "I agree")).toBeVisible();
    await expect(page.locator("h1")).toHaveText("Signing has ended");
    await audit(page);
  });
});

test("the warning lets the signer stay", async ({ page, server }) => {
  // Hold the warning open for axe, however long the scan takes.
  const start = Date.now();
  await page.clock.setFixedTime(start);
  await page.goto(await (await server.send()).mail());
  await expect(button(page, "I agree")).toBeVisible();
  await page.clock.setFixedTime(start + 19 * 60_000);
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await expect(page.getByRole("alertdialog")).toBeVisible();
  await audit(page);
  await button(page, "Stay").click();
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
  await expect(button(page, "I agree")).toBeVisible();
});
