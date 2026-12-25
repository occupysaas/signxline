import { expect, test } from "vitest";

import { t } from "../strings.ts";
import { at, openApp, opened, press } from "../test/server.ts";

test("help names the sender and how to reach them", async () => {
  const { place } = await openApp("/s/t", opened(at("overview")));
  await press(place, t("help"));
  const dialog = place.querySelector("dialog");
  expect(dialog?.textContent).toContain("Ana Ruiz");
  expect(dialog?.textContent).toContain("Example Homes");
  const link = dialog?.querySelector("a");
  expect(link?.textContent).toBe("ana@example.test");
  expect(link?.getAttribute("href")).toBe("mailto:ana@example.test");
});

test("an address can't add anything to the mail", async () => {
  const sender = { name: "A", email: "a@b.test?bcc=c@d.test&body=x", company: "" };
  const { place } = await openApp("/s/t", opened(at("overview", { sender })));
  await press(place, t("help"));
  const link = place.querySelector("dialog a")?.getAttribute("href");
  expect(link).toBe("mailto:a@b.test%3Fbcc%3Dc@d.test%26body%3Dx");
});
