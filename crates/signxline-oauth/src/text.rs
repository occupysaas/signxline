use crate::{pages::escape, session::read_cookie};
use axum::{extract::Request, http::header, middleware::Next, response::Response};
use signxline_core::password_rules::BrokenRule;
use signxline_i18n::{COOKIE, Catalogues, Language, fill};
use std::sync::LazyLock;

static TEXTS: LazyLock<Catalogues> = LazyLock::new(|| {
    Catalogues::new(&[
        ("en", include_str!("../locales/en.json")),
        ("es", include_str!("../locales/es.json")),
    ])
});

tokio::task_local! {
    static LANGUAGE: Language;
}

pub(crate) async fn localise(req: Request, next: Next) -> Response {
    let cookie = read_cookie(req.headers(), COOKIE);
    // Several lines count as one list.
    let accept: Vec<_> = req
        .headers()
        .get_all(header::ACCEPT_LANGUAGE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect();
    let accept = accept.join(",");
    let language = TEXTS.choose(cookie.as_ref().map(|c| c.expose()), Some(&accept));
    LANGUAGE.scope(language, next.run(req)).await
}

pub(crate) fn language() -> Language {
    LANGUAGE.try_with(|l| *l).unwrap_or(Language::ENGLISH)
}

pub(crate) fn t(key: &str) -> String {
    escape(TEXTS.text(language(), key))
}

pub(crate) fn f(key: &str, values: &[(&str, &str)]) -> String {
    escape(&fill(TEXTS.text(language(), key), values))
}

pub(crate) fn with_markup(key: &str, name: &str, html: &str) -> String {
    fill(&t(key), &[(name, html)])
}

#[derive(Clone, Copy)]
pub(crate) enum Message<'a> {
    Key(&'static str),
    ProviderFailed(&'a str),
    Password(BrokenRule),
}

impl Message<'_> {
    pub(crate) fn html(self) -> String {
        match self {
            Self::Key(key) => t(key),
            Self::ProviderFailed(name) => f("login.providerFailed", &[("name", name)]),
            Self::Password(rule) => password_error(rule),
        }
    }
}

fn password_error(rule: BrokenRule) -> String {
    match rule {
        BrokenRule::TooShort(min) => f("password.short", &[("min", &min.to_string())]),
        BrokenRule::NoUpper => t("password.upper"),
        BrokenRule::NoLower => t("password.lower"),
        BrokenRule::NoDigit => t("password.digit"),
        BrokenRule::NoSpecial => t("password.special"),
        BrokenRule::NoDigitOrSpecial => t("password.digitOrSpecial"),
        BrokenRule::Forbidden => t("password.forbidden"),
    }
}

#[test]
fn translations_match() {
    let problems = TEXTS.problems();
    assert!(problems.is_empty(), "{problems:?}");
}
