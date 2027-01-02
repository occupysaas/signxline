import { locale, words } from "./i18n";
import { visible } from "./switch";

export const dateTime = (date: Date) => new Intl.DateTimeFormat(locale(), {
  year: "numeric", month: "short", day: "numeric", hour: "numeric", minute: "numeric",
  timeZoneName: "shortOffset",
}).format(date);
/** An instant of the server on the clock of `zone`, with its offset there and in UTC. */
export function localInstant(utc: string, timeZone = zone()): string {
  const at = new Date(utc);
  const local = new Intl.DateTimeFormat(locale(), {
    year: "numeric", month: "short", day: "numeric", hour: "numeric", minute: "numeric",
    timeZone, timeZoneName: "shortOffset",
  });
  return words("time").instant({ date: local.format(at), zone: timeZone, utc: at.toISOString().slice(0, 16).replace("T", " ") });
}
export const zone = () => Intl.DateTimeFormat(locale()).resolvedOptions().timeZone;

export function label(labels: Record<string, string>, key: string) {
  return Object.hasOwn(labels, key) ? labels[key] : visible(key);
}

