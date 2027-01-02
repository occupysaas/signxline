import { expect, it } from "vitest";
import { createApp, h, nextTick } from "vue";
import { parse, NodeTypes, type TemplateChildNode } from "@vue/compiler-dom";
import Groups from "./Groups.vue";
import Language from "./Language.vue";
import { dateTime } from "./display";
import { checks, eventText, effect } from "./format";
import { cookie, locale, use } from "./i18n";
import { resetSettings } from "./queue";

it("switches languages without replacing an unsaved form or its dates", async () => {
  await use("es");
  const date = new Date("2027-01-15T12:00:00Z");
  const root = document.createElement("div");
  const app = createApp(() => [
    h(Language), h(Groups, { groups: [], profiles: [], brands: [], save() {} }),
    h("time", dateTime(date)),
  ]);
  app.mount(root);
  try {
    const month = () => date.toLocaleString(locale(), { month: "short" });
    const before = root.querySelector("time")!.textContent;
    expect(before).toContain(month());
    expect(root.textContent).toContain("Nuevo grupo");
    root.querySelector("button")!.click();
    await nextTick();
    const input = root.querySelector("input")!;
    input.value = "Equipo";
    input.dispatchEvent(new Event("input"));
    expect(root.textContent).toContain("Guardar grupo");
    const menu = root.querySelector("select")!;
    menu.value = "en";
    menu.dispatchEvent(new Event("change"));
    await nextTick();
    expect(root.textContent).toContain("Save group");
    expect(root.querySelector("input")).toBe(input);
    expect(input.value).toBe("Equipo");
    expect(root.querySelector("time")!.textContent).toContain(month());
    expect(root.querySelector("time")!.textContent).not.toBe(before);
  } finally {
    app.unmount();
    resetSettings();
    document.cookie = `${cookie}=; Path=/; Max-Age=-1`;
    await use("en");
  }
});

it("translates history by action and channel and preserves server details", async () => {
  const event = { at: "", actor: "", action: "mail_sent", kind: "Text sent (channel: sms)", channel: "sms" };
  await use("es");
  try {
    expect(eventText(event)).toBe("SMS enviado (channel: sms)");
    expect(eventText({ ...event, channel: "whatsapp" })).toBe("Mensaje de WhatsApp enviado (channel: sms)");
    expect(eventText({ ...event, action: "future" })).toBe(event.kind);
  } finally {
    await use("en");
  }
});

it("only offers supported phone verification methods", () => {
  expect(Object.keys(checks)).toEqual(["none", "text", "call"]);
});

it("inflects the first delay and repeat interval independently", () => {
  const notice = { defaults: false, expire: false, days: 0, warn: 0, remind: true, delay: 2, repeat: 1 };
  expect(effect(notice, notice)[0]).toBe("First reminder after 2 days. Then every 1 day.");
  expect(effect({ ...notice, delay: 1, repeat: 3 }, notice)[0]).toBe("First reminder after 1 day. Then every 3 days.");
});

const components = import.meta.glob<string>("./**/*.vue", { eager: true, query: "?raw", import: "default" });
it.each(Object.entries(components))("%s has no untranslated template text", (_, source) => {
  const template = source.slice(source.indexOf("<template>") + 10, source.lastIndexOf("</template>"));
  const attributes = ["placeholder", "title", "aria-label", "alt"];
  const literals: string[] = [];
  function check(text: string) {
    if (/\p{L}/u.test(text.replace(/\bsignxline\b/g, ""))) literals.push(text);
  }
  function expression(source: string) {
    // Catch direct literals and the result branches of a conditional, not comparisons to codes.
    for (const match of source.matchAll(/(?:^|[?:])\s*(["'`])(.*?)\1\s*(?=:|$)/g)) check(match[2]);
  }
  function visit(node: TemplateChildNode) {
    if (node.type === NodeTypes.TEXT) check(node.content);
    if (node.type === NodeTypes.INTERPOLATION) expression(node.content.loc.source.trim());
    if (node.type !== NodeTypes.ELEMENT) return;
    for (const prop of node.props) {
      if (prop.type === NodeTypes.ATTRIBUTE && attributes.includes(prop.name)) check(prop.value?.content ?? "");
      if (prop.type === NodeTypes.DIRECTIVE && prop.name === "bind" && attributes.includes(prop.arg?.loc.source ?? ""))
        expression(prop.exp?.loc.source.trim() ?? "");
    }
    node.children.forEach(visit);
  }
  parse(template).children.forEach(visit);
  expect(literals).toEqual([]);
});
