import type { EventInfo, Notice, Person } from "./api";
import { locale, words } from "./i18n";

export const common = words("common");
export const labels = words("labels");
export const kinds = words("kinds");
export const invitations = words("invitations");
export const checks = words("checks");
export const events = words("events");
const verification = words("verification");
const position = words("place");
const notice = words("notice");

function inches(points: number) {
  return (points / 72).toLocaleString(locale(), { minimumFractionDigits: 2, maximumFractionDigits: 2 });
}
export const place = {
  size: (w: number, h: number) => position.size({ width: inches(w), height: inches(h) }),
  at: (x: number, y: number) => position.at({ x: inches(x), y: inches(y) }),
  page: (page: number) => position.page({ page }),
};

function reminders({ remind, delay, repeat }: Notice) {
  if (!remind) return notice.quiet;
  if (!repeat) return notice.single(delay);
  return `${notice.first(delay)} ${notice.repeat(repeat)}`;
}

export function effect(of: Notice, installed: Notice) {
  const expiry = of.defaults || !of.expire ? installed : of;
  return [
    reminders(of.defaults ? installed : of),
    ...expiry.days ? [notice.expire(expiry.days), expiry.warn ? notice.warn(expiry.warn) : notice.unwarned] : [notice.endless],
  ];
}

export function phoneCheck(person?: Person) {
  const check = person?.verification;
  if (!check || check.method === "none" || !person?.check) return person?.check;
  // The editable numbers can differ from those chosen for display by the server.
  const start = person.check.indexOf("(");
  if (start < 0 || !person.check.endsWith(")")) return person.check;
  const numbers = person.check.slice(start + 1, -1);
  return check.method === "text" ? verification.smsCode({ numbers }) : verification.phoneCode({ numbers });
}

export function details(p: Person) {
  return [invitations[p.delivery ?? "email"], p.number, phoneCheck(p) ?? checks.none].filter(Boolean).join(" · ");
}

export function eventText({ action, channel, kind, system }: EventInfo) {
  if (!action) return kind;
  const phone = channel === "sms" || channel === "whatsapp" ? events[channel] : undefined;
  const known: Record<string, string> = phone && Object.hasOwn(phone, action) ? phone : events.actions;
  if (!Object.hasOwn(known, action)) return kind;
  const sentence = action === "completed" && system ? events.envelope_completed : known[action];
  const start = kind.indexOf(" (");
  return sentence + (start < 0 ? "" : kind.slice(start));
}
