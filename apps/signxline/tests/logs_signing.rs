//! No token, access code, cookie, address, name or subject in the logs of a
//! recipient's way in (Plan 1.5 spec §7.2): the mail by the worker, the link,
//! the codes and a view, with the log of every crate captured at every level.
//! Also what goes to the `log` crate, which signxline doesn't collect: rustls
//! writes there while a mail is sent. A binary of its own, as
//! `logs_envelopes.rs` says.

mod common;
#[path = "../../../crates/signxline-mail/tests/common/mod.rs"]
mod eml;
#[path = "../../../crates/signxline-mail/tests/server/mod.rs"]
mod server;

use std::sync::Mutex;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use common::render_setup;
use common::rest::{Rest, rest};
use eml::Eml;
use serde_json::{Value, json};
use server::{Script, Server};
use signxline::server::{router, signing_state};
use signxline::telemetry;
use signxline_mail::{Mailer, SmtpMailer, SmtpOptions, Tls};
use signxline_signing::deliver;
use signxline_store::DELIVER_MAIL_KIND;
use time::OffsetDateTime;
use tower::ServiceExt;

const ORIGIN: &str = "http://localhost:8080";
const NAME: &str = "Marigold Fenwick";
const ADDRESS: &str = "marigold.fenwick@example.test";
const CLIENT_USER: &str = "orchard-7731";
/// What the request for a view says beside the person.
const SAID: &str = "greengage-4418";
const SUBJECT: &str = "Orchard lease 5f3a9c";

/// Keeps what is written to the `log` crate.
struct Lines(Mutex<String>);

impl log::Log for Lines {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, record: &log::Record<'_>) {
        let line = format!("{} {}\n", record.target(), record.args());
        self.0.lock().unwrap().push_str(&line);
    }
    fn flush(&self) {}
}

static LINES: Lines = Lines(Mutex::new(String::new()));

fn captured_log() -> String {
    let buf = tracing_test::internal::global_buf().lock().unwrap().clone();
    String::from_utf8_lossy(&buf).into_owned()
}

async fn send(e: &Rest, code: &str, client_user: Option<&str>) -> String {
    let envelope = json!({
        "status": "sent",
        "emailSubject": SUBJECT,
        "documents": [{
            "documentId": "1",
            "name": "a.pdf",
            "documentBase64": STANDARD.encode(common::pdf_noting("x")),
        }],
        "recipients": {"signers": [{
            "recipientId": "1", "name": NAME, "email": ADDRESS, "accessCode": code,
            "clientUserId": client_user,
            "tabs":{"textTabs":[{"documentId":"1","pageNumber":"1","xPosition":"10","yPosition":"10"}]},
        }]},
    });
    let made = e.call(Method::POST, "/envelopes", envelope).await;
    made["envelopeId"].as_str().unwrap().to_owned()
}

fn link_token(mail: &str) -> String {
    let text = Eml::parse(mail).part("text/plain");
    let start = format!("{ORIGIN}/s/");
    let (_, rest) = text.split_once(&start).expect("it has a link");
    rest.split_whitespace().next().unwrap().to_owned()
}

/// A request of the page: the status, the cookie it set and the body.
async fn page(
    http: &Router,
    method: Method,
    path: &str,
    cookie: &str,
    body: Value,
) -> (StatusCode, String, Value) {
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "localhost:8080")
        .header(header::ORIGIN, ORIGIN)
        .header("x-signxline-signing", "1")
        .header(header::COOKIE, cookie)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = http.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let set = res.headers().get(header::SET_COOKIE);
    let set = set.map_or("", |v| v.to_str().unwrap());
    let set = set.split(';').next().unwrap().to_owned();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, set, body)
}

/// The token of a view of an envelope whose signer has a `clientUserId`.
async fn view(e: &Rest, code: &str) -> String {
    let envelope = send(e, code, Some(CLIENT_USER)).await;
    let request = json!({
        "assertionId": SAID,
        "authenticationMethod": "Password",
        "clientUserId": CLIENT_USER,
        "email": ADDRESS,
        "frameAncestors": [format!("https://{SAID}.example")],
        "messageOrigins": [format!("https://{SAID}.example")],
        "returnUrl": format!("https://app.example/?state={SAID}"),
        "userName": NAME,
    });
    let path = format!("/envelopes/{envelope}/views/recipient");
    let made = e.call(Method::POST, &path, request).await;
    let url = made["url"].as_str().unwrap();
    let start = format!("{ORIGIN}/signing/view/");
    url.strip_prefix(&start).unwrap().to_owned()
}

#[tokio::test]
#[tracing_test::traced_test]
async fn the_way_in_logs_no_secret() {
    let plain = Server::start(Script::new(Tls::None)).await;
    let e = rest(|config| config.email = Some(plain.config(Tls::None))).await;
    // signxline takes nothing from the log crate: what other crates write
    // there isn't theirs to show.
    telemetry::init_tracing(&e.app.config.log);
    assert_eq!(log::max_level(), log::LevelFilter::Off);
    log::set_logger(&LINES).unwrap();
    log::set_max_level(log::LevelFilter::Trace);

    let (code, wrong) = ("Pear-71-Quince", "Plum-28-Medlar");
    send(&e, code, None).await;
    let state = signing_state(&e.app).unwrap();
    let job = e
        .app
        .store
        .claim_jobs("w", &[DELIVER_MAIL_KIND], 1, Duration::from_secs(60))
        .await
        .unwrap()
        .remove(0);
    deliver::run(
        &state,
        &plain.mailer(Tls::None),
        &job,
        OffsetDateTime::now_utc(),
    )
    .await
    .unwrap();
    let mut mails = plain.seen().mails;
    assert_eq!(mails.len(), 1);

    // By TLS: once with a certificate nobody vouches for, then taken.
    for tls in [Tls::Implicit, Tls::StartTls] {
        send(&e, code, None).await;
        let server = Server::start(Script::new(tls)).await;
        let lease = Duration::from_secs(60);
        let claimed = e.app.store.claim_jobs("w", &[DELIVER_MAIL_KIND], 1, lease);
        let job = claimed.await.unwrap().remove(0);
        let strict = SmtpMailer::new(&server.config(tls), SmtpOptions::default()).unwrap();
        for (mailer, works) in [(strict, false), (server.mailer(tls), true)] {
            let mailer: &dyn Mailer = &mailer;
            let sent = deliver::run(&state, mailer, &job, OffsetDateTime::now_utc());
            assert_eq!(sent.await.is_ok(), works);
        }
        mails.extend(server.seen().mails);
    }
    assert_eq!(mails.len(), 3);
    let tokens: Vec<_> = mails.iter().map(|mail| link_token(mail)).collect();

    let http = router(e.app.clone(), &render_setup());
    e.call(
        Method::PUT,
        "/consumer_disclosure/en",
        json!({"enableEsign":"false"}),
    )
    .await;
    let views = [view(&e, code).await, view(&e, code).await];
    let sessions = "/signing/api/sessions";
    let mut secrets = Vec::new();
    for (kind, token, finish) in [
        ("link", &tokens[0], false),
        ("view", &views[0], false),
        ("link", &tokens[1], true),
        ("view", &views[1], true),
    ] {
        let path = match kind {
            "link" => format!("/s/{token}"),
            _ => format!("/signing/view/{token}"),
        };
        page(&http, Method::GET, &path, "", Value::Null).await;
        let body = json!({"kind": kind, "token": token});
        let (status, cookie, opened) = page(&http, Method::POST, sessions, "", body).await;
        assert_eq!(status, StatusCode::CREATED);
        let own = format!("{sessions}/{}", opened["id"].as_str().unwrap());
        if kind == "view" {
            let secret = opened["secret"].as_str().unwrap();
            secrets.push(secret.to_owned());
            let req = Request::get(&own)
                .header(header::HOST, "localhost:8080")
                .header(header::AUTHORIZATION, format!("Bearer {secret}"))
                .body(Body::empty())
                .unwrap();
            assert_eq!(
                http.clone().oneshot(req).await.unwrap().status(),
                StatusCode::OK
            );
        }
        let codes = format!("{own}/access-code");
        for (code, wanted) in [(wrong, StatusCode::FORBIDDEN), (code, StatusCode::OK)] {
            let answer = page(&http, Method::POST, &codes, &cookie, json!({"code": code}));
            assert_eq!(answer.await.0, wanted);
        }
        let (_, _, state) = page(&http, Method::GET, &own, &cookie, Value::Null).await;
        assert_eq!(state["envelope"]["subject"], SUBJECT);
        let go = page(
            &http,
            Method::POST,
            &format!("{own}/continue"),
            &cookie,
            json!({}),
        )
        .await;
        assert_eq!(go.2["step"], "fields");
        let (_, _, content) = page(
            &http,
            Method::GET,
            &format!("{own}/content"),
            &cookie,
            Value::Null,
        )
        .await;
        let field = content["fields"][0]["id"].as_str().unwrap();
        let saved = page(
            &http,
            Method::PUT,
            &format!("{own}/values/{field}"),
            &cookie,
            json!({"seq":1,"value":"private-field-498"}),
        )
        .await;
        assert_eq!(saved.0, StatusCode::NO_CONTENT);
        let mut bytes = Vec::new();
        png::Encoder::new(&mut bytes, 1, 1)
            .write_header()
            .unwrap()
            .write_image_data(&[99])
            .unwrap();
        secrets.push(STANDARD.encode(&bytes));
        secrets.push(format!("{bytes:?}"));
        let req = Request::post(format!(
            "{own}/signatures/signature?method=typed&font=private-font-516"
        ))
        .header(header::HOST, "localhost:8080")
        .header(header::ORIGIN, ORIGIN)
        .header("x-signxline-signing", "1")
        .header(header::COOKIE, &cookie)
        .header(header::CONTENT_TYPE, "image/png")
        .body(Body::from(bytes))
        .unwrap();
        let res = http.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::CREATED);
        let body: Value =
            serde_json::from_slice(&to_bytes(res.into_body(), 1024).await.unwrap()).unwrap();
        secrets.push(body["id"].as_str().unwrap().to_owned());
        secrets.push(cookie.split_once('=').unwrap().1.to_owned());
        if finish {
            let path = format!("{own}/finish");
            for (revision, expected) in [
                (json!("stale"), StatusCode::CONFLICT),
                (content["revision"].clone(), StatusCode::OK),
            ] {
                let body = json!({"revision":revision,"values":{(field):"private-final-376"}});
                let result = page(&http, Method::POST, &path, &cookie, body).await;
                assert_eq!(result.0, expected);
                if expected == StatusCode::OK {
                    assert_eq!(result.2["step"], "done");
                }
            }
            continue;
        }
        let declined = page(
            &http,
            Method::POST,
            &format!("{own}/decline"),
            &cookie,
            json!({"reason":"private-reason-259"}),
        )
        .await;
        assert_eq!(declined.2["step"], "declined");
    }

    let log = captured_log();
    for line in ["/s/{token}", "/signing/view/{token}", "request done"] {
        assert!(log.contains(line), "the log lacks {line:?}");
    }
    let other = LINES.0.lock().unwrap().clone();
    assert!(other.contains("rustls"), "rustls writes to the log crate");
    let mut hidden = vec![
        ("a reason", "private-reason-259".to_owned()),
        ("a value", "private-field-498".to_owned()),
        ("a signature font", "private-font-516".to_owned()),
        ("the code", code.to_owned()),
        ("the code in lower case", code.to_lowercase()),
        ("the wrong code", wrong.to_owned()),
        ("the wrong code in lower case", wrong.to_lowercase()),
        ("the name", NAME.to_owned()),
        ("the address", ADDRESS.to_owned()),
        ("the subject", SUBJECT.to_owned()),
        ("a final value", "private-final-376".to_owned()),
        ("the client user ID", CLIENT_USER.to_owned()),
        ("what else the view's request says", SAID.to_owned()),
    ];
    hidden.extend(views.into_iter().map(|token| ("a view token", token)));
    hidden.extend(tokens.into_iter().map(|token| ("a link's token", token)));
    hidden.extend(
        secrets
            .into_iter()
            .map(|secret| ("a session or signature secret", secret)),
    );
    for (what, value) in hidden {
        assert!(!value.is_empty());
        assert!(!log.contains(&value), "{what} is in the log");
        assert!(!other.contains(&value), "{what} went to the log crate");
    }
}
