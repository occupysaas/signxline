import { readFileSync, readdirSync } from "node:fs";

import { expect, test } from "vitest";
import { parse, type SFCTemplateBlock } from "vue/compiler-sfc";

import { ApiError } from "./api.ts";
import { problemText, t } from "./strings.ts";

test("variables are put in as they are", () => {
  expect(t("overview.pages", { count: "12" })).toBe("12 pages");
  expect(t("overview.pages", { count: "$& {count}" })).toBe("$& {count} pages");
});

test("each error has words, also an unknown one", () => {
  expect(problemText(new ApiError("offline"))).toBe(t("error.offline"));
  expect(problemText(new ApiError("too_many_requests"))).toBe(t("error.too_many"));
  expect(problemText(new ApiError("something_new"))).toBe(t("error.fault"));
  expect(problemText(new Error("a secret"))).toBe(t("error.fault"));
});

type Node = NonNullable<SFCTemplateBlock["ast"]>["children"][number];

// Words in a template: text, and attributes that are read aloud or shown.
function words(nodes: Node[]): string[] {
  return nodes.flatMap((node) => {
    if (node.type === 2) {
      return /\p{L}/u.test(node.content) ? [node.content.trim()] : [];
    }
    if (node.type !== 1) {
      return [];
    }
    const read = ["alt", "aria-label", "placeholder", "title"];
    const given = node.props.flatMap((prop) =>
      prop.type === 6 && read.includes(prop.name) ? [prop.value?.content ?? ""] : [],
    );
    return [...given, ...words(node.children as Node[])];
  });
}

const files = readdirSync("src", { recursive: true, encoding: "utf8" }).filter((f) => f.endsWith(".vue"));

test("the check finds words", () => {
  const { descriptor } = parse('<template><p title="One">Two <b>{{ x }}</b></p></template>');
  expect(words(descriptor.template?.ast?.children ?? [])).toEqual(["One", "Two"]);
});

test.each(files)("%s has no text of its own, no markup from data and no inline style", (file) => {
  const source = readFileSync(`src/${file}`, "utf8");
  expect(words(parse(source).descriptor.template?.ast?.children ?? [])).toEqual([]);
  expect(source).not.toMatch(/v-html|innerHTML|insertAdjacentHTML|\sstyle=/);
});
