//! The signing app in the server: its page and files, with and without a build
//! of `apps/signing-ui`.

mod common;

use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode, header};
use common::{HOST, Signing, signer, signing};
use uuid::Uuid;

const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
                      img-src 'self' blob: data:; font-src 'self'; connect-src 'self'; \
                      base-uri 'none'; form-action 'none'; frame-ancestors ";

async fn get(s: &Signing, host: &str, path: &str, gzip: bool) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut req = Request::get(path).header(header::HOST, host);
    if gzip {
        req = req.header(header::ACCEPT_ENCODING, "gzip, br");
    }
    let answer = s.request_raw(req.body(Body::empty()).unwrap()).await;
    let (parts, body) = answer.into_parts();
    let body = to_bytes(body, 1 << 22).await.unwrap();
    (parts.status, parts.headers, body.to_vec())
}

/// The addresses in `src` and `href` of the page.
fn files(page: &str) -> Vec<&str> {
    let parts = page.split([' ', '>']);
    parts
        .filter_map(|part| part.strip_prefix("src=\"").or(part.strip_prefix("href=\"")))
        .map(|rest| rest.trim_end_matches('"'))
        .filter(|address| !address.starts_with("data:"))
        .collect()
}

#[tokio::test]
async fn csp_is_strict() {
    let s = signing().await;
    let envelope = s.sent(vec![signer(1, 1)]).await;
    s.set_first(envelope, |r| r.client_user_id = Some("c1".to_owned()))
        .await;
    let framed = s
        .view(envelope, &["https://app.example", "https://b.example:8443"])
        .await;
    let own = s.view(envelope, &[]).await;
    let session = Uuid::new_v4();
    for (path, ancestors) in [
        ("/s/any".to_owned(), "'none'"),
        ("/signing/view/any".to_owned(), "'none'"),
        (format!("/signing/view/{own}"), "'none'"),
        (
            format!("/signing/view/{framed}"),
            "https://app.example https://b.example:8443",
        ),
        (format!("/signing/s/{session}"), "'none'"),
        ("/signing/s/no-id".to_owned(), "'none'"),
    ] {
        let (_, headers, body) = get(&s, HOST, &path, false).await;
        let policies: Vec<_> = headers
            .get_all(header::CONTENT_SECURITY_POLICY)
            .iter()
            .collect();
        assert_eq!(policies, [&format!("{POLICY}{ancestors}")], "{path}");
        assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
        assert!(!headers.contains_key(header::SET_COOKIE));
        let page = String::from_utf8(body).unwrap();
        // The policy would stop all of these.
        for inline in ["<style", "<script>", " style=", " onload="] {
            assert!(!page.contains(inline), "{inline} in {page}");
        }
        assert!(page.contains("<html lang=\"en\">"), "{page}");
    }
}

#[tokio::test]
async fn files_of_the_page() {
    let s = signing().await;
    let (status, _, page) = get(&s, HOST, "/s/any", false).await;
    let page = String::from_utf8(page).unwrap();
    if status == StatusCode::SERVICE_UNAVAILABLE {
        println!("skipped: no build of apps/signing-ui");
        assert!(page.contains("make signing-ui"), "{page}");
        assert_eq!(files(&page), [""; 0]);
        return;
    }
    assert_eq!(status, StatusCode::OK);
    let files = files(&page);
    for end in [".js", ".css"] {
        assert!(files.iter().any(|file| file.ends_with(end)), "{files:?}");
    }
    for file in files {
        let (status, headers, plain) = get(&s, HOST, file, false).await;
        assert_eq!(status, StatusCode::OK, "{file}");
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
        assert_eq!(
            headers[header::CONTENT_SECURITY_POLICY],
            "default-src 'none'; frame-ancestors 'none'"
        );
        let (status, headers, packed) = get(&s, HOST, file, true).await;
        assert_eq!(status, StatusCode::OK, "{file}");
        assert_eq!(headers[header::CONTENT_ENCODING], "gzip");
        assert_eq!(headers[header::VARY], "accept-encoding");
        assert!(packed.starts_with(&[0x1f, 0x8b]) && packed.len() < plain.len());
        let (status, ..) = get(&s, "api.example", file, false).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{file} on another host");
    }
}

#[tokio::test]
async fn no_other_files() {
    let s = signing().await;
    for path in [
        "/signing/assets/",
        "/signing/assets/none.js",
        "/signing/assets/index.html",
        "/signing/assets/..%2Findex.html",
        "/signing/assets/a/b.js",
    ] {
        let (status, headers, _) = get(&s, HOST, path, true).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(headers[header::CACHE_CONTROL], "no-store", "{path}");
    }
    let (status, ..) = get(&s, "api.example", "/s/any", false).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
