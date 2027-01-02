import { expect, test } from "vitest";
import { preferred, use, words } from "./i18n";
import { pointOn } from "./gesture";
import { visible } from "./switch";

test("catalogue English fallback uses English plural rules even in an RTL locale", async () => {
  const message = async (key: string, locale: string, count = 0) => {
    await use(preferred("", [locale]));
    if (key === "days") return words("time").days(count);
    const common: Record<string, unknown> = words("common");
    return common[key] ?? key;
  };
  expect(await message("title", "ar")).toBe("Envelopes");
  expect(await message("days", "ar", 1)).toBe("1 day");
  expect(await message("days", "ar", 2)).toBe("2 days");
  expect(await message("days", "en", 0)).toBe("0 days");
  expect(await message("missing", "en")).toBe("missing");
});

test("catalogue names expose overrides and line breaks", () => {
  expect(visible("<b>/\u202e\r\n")).toBe("<b>/U+202EU+000DU+000A");
});

test("catalogue layout direction leaves page points measured from the left", () => {
  const before = document.documentElement.dir;
  try {
    document.documentElement.dir = "rtl";
    const sheet = { left: 30, top: 0, width: 306, height: 396 };
    expect(pointOn({ x: 35, y: 10 }, sheet, { width: 612, height: 792 })).toEqual({ x: 10, y: 20 });
  } finally {
    document.documentElement.dir = before;
  }
});
