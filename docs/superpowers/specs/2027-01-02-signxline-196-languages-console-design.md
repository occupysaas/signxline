# Languages: console and sign-in pages (#196)

Asked for by the maintainer: signxline in the 30 languages of zeroauthy's console. This
ticket makes the console and the sign-in pages able to have more than one language and
adds English and Spanish. #198 to #201 add the other 28 and no code. Decision D-0390
(block D-0390 to D-0399).

## Goals

- Senders and admins read the console, and everybody the sign-in, consent, sign-up,
  invitation and password pages, in their language.
- A new language is one file for the console, one for the server and one entry in a list.
- Missing or extra texts, and wrong placeholders, fail a test.

**Not in this ticket:** signing page and mails (#195), texts (#139), desktop (#197), the
errors of the REST API, logs, the command line, and what senders wrote themselves.

## Approaches

| | For | Against |
|---|---|---|
| **A. Own small core, catalogues with data only (chosen)** | No new dependency. TypeScript checks each placeholder. Translators see texts, not code | About 100 lines of our own |
| B. vue-i18n, as in zeroauthy | Known | A dependency with a message compiler; placeholders are checked by tests only |
| C. Translate the English sentence itself (gettext) | Least change | A changed English word loses 29 translations silently |

## Console

- `src/locales/en.ts` has one section for each component. An entry is a text, a text with
  `{name}` places, or plural forms (`one`, `few`, `many`, `other` …) with `{count}`.
- `words("people")` gives a section. A plain text reads as a string, one with places is a
  function of its values, plural forms a function of the count and further values. Numbers
  are written in the language's way. Everything is reactive: changing the language changes
  the page in place and loses no unsaved work.
- No sentence is put together from pieces. No text stays in a `.vue` file.
- Other languages load on demand. If one can't be loaded, the page keeps its language.
- **Choice:** the cookie `signxline_language`, then the browser's languages, then English.
  A cookie and not local storage, so that the sign-in pages follow the choice. It holds a
  language code and nothing else. A menu in the banner lists each language by its own name,
  with "beta" where no fluent speaker has reviewed it. It is there in a visit too.
- Dates and numbers use the browser's regional form of the language if it has one.
- The history sends the event's code and way (`mail_sent`, `whatsapp`) beside the English
  sentence. The console translates known codes and shows the sentence for others.

## Sign-in pages

- A crate `signxline-i18n` has the list of our 30 languages, the mapping from the API's
  codes, the choice from a cookie and `Accept-Language`, and catalogues from JSON with the
  fallback to English. #139 and #195 use it too.
- `crates/signxline-oauth/locales/<code>.json`. A layer around the routes sets the language
  for the request, so that error pages have it too. `<html lang>` names it, and
  `Vary: Accept-Language, Cookie` goes with each page.
- Every value is escaped after it was put into its place. Catalogues hold no HTML.
- No menu there: the cookie or the browser decides.

## Tests

Parity of keys, places and plural forms for each language; fallback; choice; the change of
language with unsaved work; the sign-in pages in Spanish with hostile names; the console's
main pages in Spanish in a browser, without overflow at 320 px and without axe findings.
