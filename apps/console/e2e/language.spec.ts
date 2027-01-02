import { readdirSync } from "node:fs";
import { audit, button, expect, test } from "./fixture";

const codes = readdirSync("src/locales").map(name => name.replace(".ts", "")).filter(code => code !== "en");
for (const code of codes) {
  test(`language: ${code} on a narrow page`, async ({ page, server }) => {
    const narrow = () => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth);
    await page.setViewportSize({ width: 320, height: 640 });
    await page.goto(await server.visit("console", await server.draft()));
    await expect(button(page, "Add a person")).toBeVisible();
    await page.locator("select[name=language]").selectOption(code);
    await expect(page.locator("html")).toHaveAttribute("lang", code);
    await expect(button(page, "Add a person")).toHaveCount(0);
    await expect(page.locator(".sheet .field")).toBeVisible();
    await audit(page);
    expect(await narrow()).toBe(true);
    // The choice outlasts the page, and the sign-in pages follow it.
    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("lang", code);
    await expect(page.locator(".sheet .field")).toBeVisible();
    await page.goto(new URL("/console/login", page.url()).href);
    await expect(page.locator("html")).toHaveAttribute("lang", code);
    await audit(page);
    expect(await narrow()).toBe(true);
  });
}
