//! The signing app: its page, and its files at `/signing/assets/`. `build.rs`
//! puts both in from `apps/signing-ui/dist`.

use axum::Router;
use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Deserialize;

struct App {
    page: &'static str,
    files: &'static [File],
}

/// A file with a hash of its content in its name.
struct File {
    name: &'static str,
    plain: &'static [u8],
    /// The same, compressed when the app was built.
    gzip: Option<&'static [u8]>,
}

include!(concat!(env!("OUT_DIR"), "/app.rs"));

const NOT_BUILT: &str = "<!doctype html><html lang=\"en\"><title>signxline</title>\
    <h1>The signing app is not part of this build</h1>\
    <p>Run <code>make signing-ui</code>, then build signxline again.</p></html>";

/// The app's files. They hold nothing of an envelope, so they ask for no session.
pub fn router() -> Router {
    Router::new().route("/signing/assets/{name}", get(asset))
}

/// By name: a route around this one has parameters of its own.
#[derive(Deserialize)]
struct Name {
    name: String,
}

async fn asset(Path(Name { name }): Path<Name>, headers: HeaderMap) -> Response {
    file(APP.as_ref(), &name, &headers)
}

/// The page, which `ancestors` may frame.
pub(crate) fn page(ancestors: &str) -> Response {
    page_of(APP.as_ref(), ancestors)
}

fn page_of(app: Option<&App>, ancestors: &str) -> Response {
    let policy = format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' blob: data:; \
         font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; \
         frame-ancestors {ancestors}"
    );
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8".to_owned()),
        (header::CONTENT_SECURITY_POLICY, policy),
    ];
    let (status, page) = match app {
        Some(app) => (StatusCode::OK, app.page),
        None => (StatusCode::SERVICE_UNAVAILABLE, NOT_BUILT),
    };
    (status, headers, page).into_response()
}

fn file(app: Option<&App>, name: &str, asked: &HeaderMap) -> Response {
    let file = app.and_then(|app| app.files.iter().find(|file| file.name == name));
    let Some(file) = file else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let headers = [
        (header::CONTENT_TYPE, content_type(name)),
        // Another content has another name.
        (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        // For a file that is opened by itself, as an SVG can be.
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; frame-ancestors 'none'",
        ),
    ];
    let Some(gzip) = file.gzip else {
        return (headers, file.plain).into_response();
    };
    let vary = [(header::VARY, "accept-encoding")];
    if takes_gzip(asked) {
        (headers, vary, [(header::CONTENT_ENCODING, "gzip")], gzip).into_response()
    } else {
        (headers, vary, file.plain).into_response()
    }
}

/// Whether `Accept-Encoding` names `gzip` and doesn't refuse it with `q=0`.
fn takes_gzip(headers: &HeaderMap) -> bool {
    let values = headers.get_all(header::ACCEPT_ENCODING).iter();
    let mut codings = values
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','));
    codings.any(|coding| {
        let (name, weight) = coding.split_once(';').unwrap_or((coding, "q=1"));
        let weight = weight.trim().strip_prefix("q=").map(str::parse::<f32>);
        name.trim().eq_ignore_ascii_case("gzip") && matches!(weight, Some(Ok(q)) if q > 0.0)
    })
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, end)| end) {
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use axum::http::HeaderValue;

    use super::*;

    static BUILT: App = App {
        page: "<p>the app</p>",
        files: &[
            File {
                name: "index-a1.js",
                plain: b"plain",
                gzip: Some(b"packed"),
            },
            File {
                name: "font-b2.woff2",
                plain: b"font",
                gzip: None,
            },
        ],
    };

    async fn read(answer: Response) -> (StatusCode, HeaderMap, String) {
        let (parts, body) = answer.into_parts();
        let body = to_bytes(body, 1 << 20).await.unwrap().to_vec();
        (
            parts.status,
            parts.headers,
            String::from_utf8(body).unwrap(),
        )
    }

    #[tokio::test]
    async fn the_page_or_how_to_build_it() {
        let (status, _, body) = read(page_of(Some(&BUILT), "'none'")).await;
        assert_eq!((status, body.as_str()), (StatusCode::OK, BUILT.page));
        let (status, _, body) = read(page_of(None, "'none'")).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body.contains("make signing-ui"), "{body}");
    }

    #[tokio::test]
    async fn a_file_is_kept_and_packed_if_asked() {
        for (name, accept, body, kind, encoding, vary) in [
            (
                "index-a1.js",
                Some("gzip, br"),
                "packed",
                "text/javascript",
                Some("gzip"),
                true,
            ),
            (
                "index-a1.js",
                Some("br, GZIP;q=0.5"),
                "packed",
                "text/javascript",
                Some("gzip"),
                true,
            ),
            (
                "index-a1.js",
                Some("gzip;q=0, br"),
                "plain",
                "text/javascript",
                None,
                true,
            ),
            (
                "index-a1.js",
                Some("br"),
                "plain",
                "text/javascript",
                None,
                true,
            ),
            ("index-a1.js", None, "plain", "text/javascript", None, true),
            (
                "font-b2.woff2",
                Some("gzip"),
                "font",
                "font/woff2",
                None,
                false,
            ),
        ] {
            let mut asked = HeaderMap::new();
            if let Some(accept) = accept {
                asked.insert(header::ACCEPT_ENCODING, HeaderValue::from_static(accept));
            }
            let what = format!("{name} for {accept:?}");
            let (status, headers, got) = read(file(Some(&BUILT), name, &asked)).await;
            assert_eq!((status, got.as_str()), (StatusCode::OK, body), "{what}");
            let kept = "public, max-age=31536000, immutable";
            assert_eq!(headers[header::CACHE_CONTROL], kept);
            assert_eq!(headers[header::CONTENT_TYPE], kind);
            let given = headers.get(header::CONTENT_ENCODING);
            assert_eq!(given.map(|v| v.to_str().unwrap()), encoding, "{what}");
            assert_eq!(headers.contains_key(header::VARY), vary, "{what}");
        }
    }

    #[tokio::test]
    async fn no_file_is_404() {
        for (app, name) in [(Some(&BUILT), "index-a2.js"), (None, "index-a1.js")] {
            let (status, headers, _) = read(file(app, name, &HeaderMap::new())).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert!(!headers.contains_key(header::CACHE_CONTROL));
        }
    }
}
