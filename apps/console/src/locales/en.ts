// The reference for every other language (docs/languages.md). Whole sentences only, with
// `{name}` for each value. Plural forms are an object with `one` and `other`; further
// languages add the forms they need.
export const en = {
  language: {
    label: "Language",
    beta: "{name} (beta)",
    failed: "This language could not be loaded. Try again.",
  },
  time: {
    days: { one: "{count} day", other: "{count} days" },
  },
} as const;
