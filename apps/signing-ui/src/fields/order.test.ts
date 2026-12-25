import { expect, test } from "vitest";
import { field, pages } from "../test/server.ts";
import { useFields } from "./store.ts";
import { valid } from "./order.ts";

test("next wraps, skipping locked, server-set, optional and filled fields", () => {
  const a = field("A");
  const b = field("B", "checkbox", 400);
  const doc = pages([b, { ...field("C"), locked: true }, field("D", "dateSigned"),
    { ...field("E"), required: false }, a]);
  doc.values.B.value = false;
  const f = useFields(doc);
  expect(f.total).toBe(2);
  expect(f.next()?.id).toBe("A");
  expect(f.next(a)?.id).toBe("B");
  expect(f.next(b)?.id).toBe("A");
  f.set("B", true);
  f.set("A", "  ");
  expect(f.done).toBe(1);
  f.set("A", "here");
  expect(f.next()).toBeNull();
  expect(f.done).toBe(2);
});

test("a stored amount, an impossible date, and a character in two UTF-16 units", () => {
  expect(valid(field("A", "numerical"), "0".repeat(4001))).toBe(false);
  const f = useFields(pages([field("A", "numerical"), field("B", "date"),
    { ...field("C"), maxLength: 1 }]));
  f.set("A", "1,200.50");
  f.set("B", "02/29/2027");
  f.set("C", "𐐀");
  expect(f.status).toMatchObject({ A: "unsaved", B: "invalid", C: "unsaved" });
  f.set("A", "1.234");
  f.set("C", "𐐀a");
  expect(f.status).toMatchObject({ A: "invalid", C: "invalid" });
});
