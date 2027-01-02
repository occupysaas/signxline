# Languages

The console tries the language you chose in the banner, then your browser’s
languages in order, then English. The choice is saved in the
`signxline_language` cookie for a year. The server’s sign-in pages read it
too. Switching languages keeps your work on the page. If a language fails
to load, the console keeps the current one.

## Add a console language

1. In `apps/console/src/locales`, copy `es.ts` to `<code>.ts` and rename the
   catalogue inside. Use `en.ts` as the reference. Translate each message
   in full. Keep the keys and the names in braces. Use the plural forms
   listed by `new Intl.PluralRules(code).resolvedOptions().pluralCategories`.
   Keep `{count}` in `few`, `many` and `other`. In `zero`, `one` or `two`,
   omit it only if the wording makes the exact number clear. Record each
   reviewed exception in `src/i18n.test.ts`, like Spanish “Después, cada día.”
2. Add the code and the language’s own name to `languages` in
   `apps/console/src/i18n.ts`. Set `beta: true` until a fluent speaker
   has reviewed it.
3. In `apps/console`, run `npx vue-tsc --noEmit` and `npx vitest run`.
   The tests check keys, placeholders and plural forms.

The server’s pages have separate translations in
`crates/signxline-oauth/locales/<code>.json`.

## Review a language

Read the messages in context. Try editing a draft, reviewing it, checking
history and changing account settings. Check names, dates, plural forms,
errors and what each button does. Switch languages with a form open.
Try the keyboard and a narrow screen. Report the page, the wording and
your suggested correction. Remove the beta flag after fluent review.
