import { shallowRef } from "vue";
import { en } from "./locales/en";

/** The languages of the console, each by its own name. `beta`: no fluent speaker has
 * reviewed it yet. A new one needs `locales/<code>.ts` and an entry here. */
export const languages: readonly { code: string; name: string; beta?: boolean }[] = [
  { code: "en", name: "English" },
  { code: "es", name: "Español", beta: true },
];
/** The sign-in pages read it too (signxline-i18n). */
export const cookie = "signxline_language";

type Forms = Intl.LDMLPluralRule;
type Names<S> = S extends `${string}{${infer N}}${infer Rest}` ? N | Names<Rest> : never;
type Values<N extends string> = { [K in N]: string | number };
type Written<S extends string> = [Names<S>] extends [never] ? string : (values: Values<Names<S>>) => string;
type Counted<N extends string> = [N] extends [never] ? (count: number) => string : (count: number, values: Values<N>) => string;
/** What a component reads: a text, or a function where values belong into it. */
export type Words<E> = E extends string ? Written<E>
  : keyof E extends Forms ? Counted<Exclude<Names<E[keyof E]>, "count">>
  : { readonly [K in keyof E]: Words<E[K]> };
/** What a translation has to have. Languages differ in their plural forms. */
export type Translation<E> = E extends string ? string
  : keyof E extends Forms ? { other: string } & { [F in Forms]?: string }
  : { [K in keyof E]: Translation<E[K]> };
export type Catalogue = Translation<typeof en>;

const forms = new Set(["zero", "one", "two", "few", "many", "other"]);
type Node = string | { [key: string]: Node };
export const counted = (node: Node): node is { [key: string]: string } =>
  typeof node === "object" && Object.keys(node).every(key => forms.has(key));

const primary = (tag: string) => {
  const [first, ...rest] = tag.toLowerCase().split(/[-_]/);
  if (first === "zh" && !rest.includes("hans") && rest.some(part => ["tw", "hk", "mo", "hant"].includes(part))) return "";
  return first === "no" ? "nb" : first;
};
const regional = (code: string) => navigator.languages?.find(tag => primary(tag) === code) ?? code;
function setup(code: string, texts: Node) {
  const locale = regional(code);
  return { code, locale, texts, plurals: new Intl.PluralRules(code), numbers: new Intl.NumberFormat(locale) };
}
const current = shallowRef(setup("en", en));
/** The code of the language in use. */
export const language = () => current.value.code;
/** For `Intl`: the language in the browser's regional form. */
export const locale = () => current.value.locale;
export const number = (n: number) => current.value.numbers.format(n);

const fill = (text: string, values: Record<string, string | number>) => text.replace(/\{(\w+)\}/g, (place, name: string) => {
  const value = Object.hasOwn(values, name) ? values[name] : place;
  return typeof value === "number" ? number(value) : value;
});

function read(path: readonly string[], english: Node): unknown {
  let node: Node | undefined = current.value.texts;
  for (const key of path) node = typeof node === "object" && Object.hasOwn(node, key) ? node[key] : undefined;
  if (typeof english === "string") {
    const text = typeof node === "string" ? node : english;
    return /\{\w+\}/.test(english) ? (values: Record<string, string | number>) => fill(text, values) : text;
  }
  if (counted(english)) {
    return (count: number, values = {}) => {
      const own = node !== undefined && counted(node) ? node : undefined;
      const text = own ? own[current.value.plurals.select(count)] ?? own.other
        : english[new Intl.PluralRules("en").select(count)] ?? english.other;
      return fill(text, { ...values, count });
    };
  }
  return section(path, english);
}
function section(path: readonly string[], english: { [key: string]: Node }): unknown {
  return new Proxy(english, {
    get: (target, key) => typeof key === "string" && Object.hasOwn(target, key) ? read([...path, key], target[key]) : undefined,
  });
}
/** The texts of a section in the language in use. Reading one in a template or a
 * `computed` follows a change of the language, so don't keep a text in a constant. */
export function words<K extends keyof typeof en>(name: K): Words<(typeof en)[K]> {
  return section([name], en[name]) as Words<(typeof en)[K]>;
}

/** The reader's own choice, then the browser's languages, then English. */
export function preferred(cookies = document.cookie, browser: readonly string[] = navigator.languages ?? []): string {
  const chosen = cookies.split("; ").find(pair => pair.startsWith(cookie + "="))?.slice(cookie.length + 1);
  for (const tag of [chosen ?? "", ...browser]) {
    const found = languages.find(({ code }) => code === primary(tag));
    if (found) return found.code;
  }
  return "en";
}

const files = import.meta.glob<{ default: Catalogue }>(["./locales/*.ts", "!./locales/en.ts", "!./locales/*.test.ts"]);
let asked = 0;
/** Changes the language in place. Without its file the page keeps the one it has; then
 * the answer is false. */
export async function use(code: string, remember = false): Promise<boolean> {
  const turn = ++asked;
  let texts: Node = en;
  if (code !== "en") {
    try {
      texts = (await files[`./locales/${code}.ts`]()).default;
    } catch {
      return false;
    }
  }
  if (turn !== asked) return true;
  current.value = setup(code, texts);
  document.documentElement.lang = code;
  if (!remember) return true;
  const secure = location.protocol === "https:" ? "; Secure" : "";
  document.cookie = `${cookie}=${code}; Path=/; Max-Age=31536000; SameSite=Lax${secure}`;
  return true;
}
/** Uses a language from now on. */
export function choose(code: string): Promise<boolean> {
  return use(code, true);
}
