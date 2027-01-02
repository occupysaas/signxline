import { afterEach, expect, it } from "vitest";
import { createApp, nextTick } from "vue";
import { choose, cookie, counted, language, languages, number, preferred, use, words, type Catalogue } from "./i18n";
import Language from "./Language.vue";
import { en } from "./locales/en";

type Node = string | { [key: string]: Node };
const files = import.meta.glob<{ default: Catalogue }>(["./locales/*.ts", "!./locales/en.ts", "!./locales/*.test.ts"], { eager: true });
const places = (text: string) => [...new Set([...text.matchAll(/\{(\w+)\}/g)].map(match => match[1]))].sort();

// Only reviewed wording that gives the exact number can omit {count}.
const implicitCounts: Record<string, string> = {
  "es.notice.repeat.one": "Después, cada día.",
};

/** What differs from English in its keys, places and plural forms. */
function problems(code: string, mine: Node | undefined, english: Node | undefined, path = ""): string[] {
  if (mine === undefined || english === undefined) return [`${path} is ${mine === undefined ? "missing" : "extra"}`];
  if (typeof english === "string" || typeof mine === "string") {
    if (typeof english !== typeof mine) return [`${path} has another shape`];
    if (!(mine as string).trim()) return [`${path} is empty`];
    return String(places(mine as string)) === String(places(english as string)) ? [] : [`${path} has other places`];
  }
  if (counted(english)) {
    const needed = new Intl.PluralRules(code).resolvedOptions().pluralCategories;
    const all = places(english.other);
    return [
      ...String(Object.keys(mine).sort()) === String([...needed].sort()) ? [] : [`${path} needs the forms ${needed}`],
      ...Object.entries(mine).filter(([form, text]) => {
        if (typeof text !== "string" || !text.trim()) return true;
        const implicit = ["zero", "one", "two"].includes(form) && implicitCounts[`${code}${path}.${form}`] === text;
        const expected = all.filter(name => name !== "count" || !implicit);
        return !all.includes("count") || String(places(text)) !== String(expected);
      }).map(([form]) => `${path}.${form} has other places`),
    ];
  }
  return [...new Set([...Object.keys(english), ...Object.keys(mine)])].flatMap(key => problems(code, mine[key], english[key], `${path}.${key}`));
}

afterEach(async () => {
  document.cookie = `${cookie}=; Path=/; Max-Age=-1`;
  await use("en");
});

it("lists exactly the languages that have a file", () => {
  const codes = Object.keys(files).map(path => path.slice("./locales/".length, -".ts".length));
  expect(languages.map(({ code }) => code).sort()).toEqual(["en", ...codes].sort());
});

it.each([{ code: "en", texts: en as Node }, ...Object.entries(files).map(([path, file]) => ({ code: path.slice("./locales/".length, -3), texts: file.default as Node }))])(
  "has every text in $code", ({ code, texts }) => expect(problems(code, texts, en)).toEqual([]));

it("finds what is wrong with a translation", () => {
  const english = { a: "Hi {name}", b: "Bye", days: { one: "{count} day", other: "{count} days" } };
  expect(problems("es", { a: "Hola {nombre}", b: " ", c: "x", days: { one: "{count} día", other: "{n} días" } }, english))
    .toEqual([".a has other places", ".b is empty", ".days needs the forms one,many,other", ".days.other has other places", ".c is extra"]);
});

it("rejects missing counts even when the remaining places match", () => {
  const forms = { zero: "days", one: "day", two: "days", few: "days", many: "days", other: "days" };
  expect(problems("ar", forms, { other: "{count} days" }))
    .toEqual(Object.keys(forms).map(form => `.${form} has other places`));
});

it("prefers the reader's choice, then the browser, then English", () => {
  expect(preferred("", ["de", "es-MX", "en"])).toBe("es");
  expect(preferred(`x=1; ${cookie}=es`, ["en"])).toBe("es");
  expect(preferred(`${cookie}=xx`, ["es"])).toBe("es");
  expect(preferred("", ["ar"])).toBe("en");
  expect(preferred("", ["zh-TW", "es"])).toBe("es");
  expect(preferred("", ["zh-Hans-HK", "es"])).toBe(languages.some(({ code }) => code === "zh") ? "zh" : "es");
});

it("writes places, plurals and numbers", async () => {
  const time = words("time");
  const text = words("language");
  expect([time.days(1), time.days(2), time.days(12345)]).toEqual(["1 day", "2 days", `${number(12345)} days`]);
  // A value with braces stays what it is.
  expect(text.beta({ name: "{name}" })).toBe("{name} (beta)");
  await use("es");
  expect([text.label, time.days(1), time.days(2), time.days(1e6)]).toEqual(["Idioma", "1 día", "2 días", `${number(1e6)} días`]);
});

it("remembers only the last of two overlapping choices", async () => {
  const spanish = choose("es");
  await choose("en");
  await spanish;
  expect([language(), document.cookie]).toEqual(["en", `${cookie}=en`]);
});

it("keeps its language when another can't be loaded", async () => {
  await use("es");
  expect(await choose("xx")).toBe(false);
  expect([language(), document.cookie]).toEqual(["es", ""]);
});

it("changes the page in place and remembers it", async () => {
  const root = document.createElement("div");
  const app = createApp(Language);
  app.mount(root);
  const menu = root.querySelector("select")!;
  menu.value = "es";
  menu.dispatchEvent(new Event("change"));
  await expect.poll(() => root.textContent).toContain("Idioma");
  await nextTick();
  expect([menu.value, document.documentElement.lang, document.cookie]).toEqual(["es", "es", `${cookie}=es`]);
  app.unmount();
});
