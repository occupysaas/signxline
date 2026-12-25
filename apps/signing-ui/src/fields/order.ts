import type { Field, Place, Value } from "../api.ts";
import { t, type Key } from "../strings.ts";

export function fixed(field: Field) {
  return field.locked || ["fullName", "firstName", "lastName", "emailAddress", "dateSigned", "note"].includes(field.kind);
}

export function label(field: Field) {
  return field.label.trim() || t(`field.${field.kind}` as Key);
}

export function pageName(place: Pick<Place, "document" | "page">, name?: string) {
  return t("pages.page", { document: name || String(place.document), page: String(place.page) });
}

export function order(a: Field, b: Field) {
  const [p] = a.places;
  const [q] = b.places;
  return p.document - q.document || p.page - q.page || p.y - q.y || p.x - q.x;
}

export function filled(value: Value | null) {
  return typeof value === "string" ? !!value.trim() : !!value;
}

export function choices(field: Field) {
  return (field.options ?? []).filter(option => typeof option !== "string");
}

// Hints while typing. The server checks every value again.
export function valid(field: Field, value: Value | null) {
  if (value === null) return true;
  if (field.kind === "list") return choices(field).some(option => option.value === value);
  if (field.kind === "radioGroup") return field.places.some(place => place.option === value);
  if (typeof value !== "string" || !value) return true;
  if (new TextEncoder().encode(value).length > 4000) return false;
  if (field.maxLength != null && [...value].length > field.maxLength) return false;
  switch (field.kind) {
    case "number":
      return /^-?\d+(\.\d+)?$/.test(value);
    case "numerical": {
      const amount = Number(value.replaceAll(",", ""));
      const bounds = field.numerical;
      return /^-?(\d+|\d{1,3}(,\d{3})+)(\.\d{1,2})?$/.test(value)
        && amount >= Number(bounds?.min ?? -999999999.99) && amount <= Number(bounds?.max ?? 999999999.99);
    }
    case "email":
      return new TextEncoder().encode(value).length <= 254 && !/[\s\p{Cc}]/u.test(value)
        && /^[^@]+@[^@.]+(\.[^@.]+)+$/.test(value);
    case "date": {
      if (!/^\d\d\/\d\d\/\d{4}$/.test(value)) return false;
      const iso = toISO(value);
      const date = new Date(iso);
      return /^\d{4}-\d\d-\d\d$/.test(iso) && !iso.startsWith("0000")
        && Number.isFinite(date.getTime()) && date.toISOString().startsWith(iso);
    }
    default:
      return true;
  }
}

export function toISO(value: string) {
  return value.replace(/^(\d\d)\/(\d\d)\/(\d{4})$/, "$3-$1-$2");
}
