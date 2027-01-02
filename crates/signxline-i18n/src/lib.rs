//! The languages of signxline: their list, which one a reader gets, and the texts.

use std::collections::{BTreeMap, BTreeSet};

/// The cookie with the reader's own choice. It holds a code of [`Language`].
pub const COOKIE: &str = "signxline_language";

/// One of our languages, by its primary subtag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Language(&'static str);

/// The languages that signxline is translated into or will be. What a surface has
/// today is in its [`Catalogues`].
const KNOWN: [&str; 30] = [
    "en", "fr", "de", "es", "it", "pt", "nl", "pl", "sv", "ja", "zh", "ko", "tr", "uk", "cs", "da",
    "fi", "nb", "ro", "hu", "id", "vi", "el", "bg", "hr", "sk", "sl", "ca", "th", "hi",
];

impl Language {
    pub const ENGLISH: Self = Self("en");

    pub fn all() -> impl Iterator<Item = Self> {
        KNOWN.into_iter().map(Self)
    }
    pub fn code(self) -> &'static str {
        self.0
    }
    /// The language of a code such as `pt_BR`, `fr-CA` or `no`. Traditional Chinese
    /// isn't simplified Chinese, so it is none of ours.
    pub fn parse(code: &str) -> Option<Self> {
        let code = code.trim().to_ascii_lowercase().replace('_', "-");
        let (primary, rest) = code.split_once('-').unwrap_or((&code, ""));
        let has = |wanted: &[&str]| rest.split('-').any(|p| wanted.contains(&p));
        let primary = match primary {
            "no" => "nb",
            "zh" if !has(&["hans"]) && has(&["tw", "hk", "mo", "hant"]) => return None,
            other => other,
        };
        KNOWN.into_iter().find(|k| *k == primary).map(Self)
    }
}

/// The languages of an `Accept-Language` value, the most wanted first.
fn accepted(header: &str) -> Vec<Language> {
    let mut wanted: Vec<(u16, Language)> = header
        .split(',')
        .take(32)
        .filter_map(|part| {
            let part = part.to_ascii_lowercase();
            let mut pieces = part.split(';');
            let language = Language::parse(pieces.next()?)?;
            let weight = match pieces.find_map(|p| p.trim().strip_prefix("q=")) {
                None => 1000,
                Some(q) => match q.trim().parse::<f32>() {
                    Ok(q) if (0.0..=1.0).contains(&q) => (q * 1000.0) as u16,
                    _ => 0,
                },
            };
            (weight > 0).then_some((weight, language))
        })
        .collect();
    wanted.sort_by_key(|(weight, _)| std::cmp::Reverse(*weight));
    wanted.into_iter().map(|(_, language)| language).collect()
}

/// The texts of one surface, by language and key.
pub struct Catalogues(BTreeMap<Language, BTreeMap<String, String>>);

impl Catalogues {
    /// From one flat JSON object of texts for each language. They are compiled in, so
    /// a broken one is a mistake of ours that the tests find.
    ///
    /// # Panics
    /// If a code or a file can't be read, or English is missing.
    pub fn new(files: &[(&str, &str)]) -> Self {
        let all: BTreeMap<_, _> = files
            .iter()
            .map(|(code, json)| {
                let language = Language::parse(code).expect("a language of ours");
                (language, serde_json::from_str(json).expect("a catalogue"))
            })
            .collect();
        assert!(all.contains_key(&Language::ENGLISH), "English is missing");
        Self(all)
    }

    /// The reader's choice, then the browser's languages, then English, of those that
    /// this surface has.
    pub fn choose(&self, chosen: Option<&str>, accept: Option<&str>) -> Language {
        chosen
            .and_then(Language::parse)
            .into_iter()
            .chain(accepted(accept.unwrap_or_default()))
            .find(|l| self.0.contains_key(l))
            .unwrap_or(Language::ENGLISH)
    }

    /// The text, else the English one.
    ///
    /// # Panics
    /// If English has no such key.
    pub fn text(&self, language: Language, key: &str) -> &str {
        self.0
            .get(&language)
            .and_then(|texts| texts.get(key))
            .or_else(|| self.0[&Language::ENGLISH].get(key))
            .unwrap_or_else(|| panic!("no text {key}"))
    }

    /// What is wrong with the translations, for a test: missing and extra keys, empty
    /// texts and other places than in English.
    pub fn problems(&self) -> Vec<String> {
        let english = &self.0[&Language::ENGLISH];
        let mut found = vec![];
        for (language, texts) in &self.0 {
            let code = language.code();
            let keys: BTreeSet<_> = english.keys().chain(texts.keys()).collect();
            for key in keys {
                match (english.get(key), texts.get(key)) {
                    (Some(_), None) => found.push(format!("{code}: {key} is missing")),
                    (None, _) => found.push(format!("{code}: {key} is not in English")),
                    (Some(_), Some(t)) if t.trim().is_empty() => {
                        found.push(format!("{code}: {key} is empty"));
                    }
                    (Some(e), Some(t)) if places(e) != places(t) => {
                        found.push(format!("{code}: {key} has other places"));
                    }
                    _ => {}
                }
            }
        }
        found
    }
}

/// The names in braces, sorted.
fn places(text: &str) -> Vec<&str> {
    let mut names: Vec<_> = text
        .split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}').map(|(name, _)| name))
        .collect();
    names.sort_unstable();
    names
}

/// Puts the values into their places, in one pass: a value with braces stays as it is.
pub fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let value = after.split_once('}').and_then(|(name, tail)| {
            let (_, value) = values.iter().find(|(n, _)| *n == name)?;
            Some((value, tail))
        });
        match value {
            Some((value, tail)) => {
                out.push_str(value);
                rest = tail;
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> Catalogues {
        Catalogues::new(&[
            ("en", r#"{"a":"Hello {name}","b":"Bye"}"#),
            ("es", r#"{"a":"Hola {name}"}"#),
        ])
    }

    #[test]
    fn codes_of_the_api() {
        for (code, ours) in [
            ("pt_BR", "pt"),
            ("fr_CA", "fr"),
            ("en-GB", "en"),
            ("es_MX", "es"),
            ("no", "nb"),
            ("nb-NO", "nb"),
            ("zh_CN", "zh"),
            ("zh-Hans-SG", "zh"),
            ("zh-Hans-HK", "zh"),
            ("CA", "ca"),
        ] {
            assert_eq!(Language::parse(code).unwrap().code(), ours, "{code}");
        }
        for none in [
            "zh_TW",
            "zh-Hant",
            "zh-HK",
            "ar",
            "",
            "*",
            "english",
            "e\u{301}n",
        ] {
            assert_eq!(Language::parse(none), None, "{none}");
        }
        assert_eq!(Language::all().count(), 30);
    }

    #[test]
    fn choice() {
        let c = two();
        let pick = |cookie, header| c.choose(cookie, header).code();
        assert_eq!(pick(None, None), "en");
        assert_eq!(pick(None, Some("de, es-MX;q=0.8, en;q=0.5")), "es");
        assert_eq!(pick(None, Some("en;q=0.5, es;q=0.9")), "es");
        assert_eq!(pick(None, Some("en;Q=0.1, es;q=0.9")), "es");
        assert_eq!(pick(None, Some("es;q=0, en")), "en");
        assert_eq!(pick(None, Some("es;q=x, *;q=1, ,;")), "en");
        assert_eq!(pick(Some("es"), Some("en")), "es");
        assert_eq!(pick(Some("de"), Some("es")), "es");
        assert_eq!(pick(Some("../x"), Some("en")), "en");
    }

    #[test]
    fn texts() {
        let c = two();
        let es = Language::parse("es").unwrap();
        assert_eq!(
            fill(c.text(es, "a"), &[("name", "{name} {b")]),
            "Hola {name} {b"
        );
        assert_eq!(c.text(es, "b"), "Bye");
        assert_eq!(fill("{x} {", &[]), "{x} {");
        assert_eq!(c.problems(), ["es: b is missing"]);
        let bad = Catalogues::new(&[
            ("en", r#"{"a":"Hi {name}","b":"Bye"}"#),
            ("es", r#"{"a":"Hola {nombre}","b":" ","c":"Más"}"#),
        ]);
        assert_eq!(
            bad.problems(),
            [
                "es: a has other places",
                "es: b is empty",
                "es: c is not in English"
            ]
        );
    }
}
