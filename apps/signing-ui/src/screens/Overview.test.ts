import { expect, test } from "vitest";

import { t } from "../strings.ts";
import { SESSION, at, envelope, openApp, opened, press } from "../test/server.ts";

test("who sent what, and Continue", async () => {
  const { place, calls } = await openApp("/s/t", opened(at("overview")), { body: at("fields") });
  for (const words of ["Ana Ruiz", "Example Homes", "The lease", "Please read it.", "lease.pdf"]) {
    expect(place.textContent).toContain(words);
  }
  await press(place, t("continue"));
  expect(calls[1]).toMatchObject({ method: "POST", path: `${SESSION}/continue` });
});

test("an empty subject or message leaves no empty row", async () => {
  const { place } = await openApp("/s/t", opened(at("overview", { envelope: { ...envelope, subject: "", message: " " } })));
  const names = [...place.querySelectorAll("dt")].map((name) => name.textContent);
  expect(names).toEqual([t("from")]);
});

test("pages are counted, and those without text are named", async () => {
  const documents = [
    { id: 1, name: "one.pdf", pages: 1, withoutText: [] },
    { id: 2, name: "scan.pdf", pages: 12, withoutText: [2, 4] },
  ];
  const { place } = await openApp("/s/t", opened(at("overview", { envelope: { ...envelope, documents } })));
  const [one, scan] = [...place.querySelectorAll("li")].map((item) => item.textContent);
  expect(one).toContain(t("overview.page"));
  expect(one).not.toContain("2, 4");
  expect(scan).toContain(t("overview.pages", { count: "12" }));
  expect(scan).toContain(t("overview.no_text", { pages: "2, 4" }));
  expect(place.textContent).toContain(t("overview.no_text_help"));
});

test("without such pages, no warning", async () => {
  const { place } = await openApp("/s/t", opened(at("overview")));
  expect(place.textContent).not.toContain(t("overview.no_text_help"));
});

test("Continue that fails says so", async () => {
  const { place } = await openApp("/s/t", opened(at("overview")), "offline");
  await press(place, t("continue"));
  expect(place.querySelector('[role="alert"]')?.textContent).toBe(t("error.offline"));
});
