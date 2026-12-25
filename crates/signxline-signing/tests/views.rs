//! A view from `createRecipientView` to the way back (Plan 1.5 spec §5.2): what
//! a browser gets for the URL of the answer.

mod common;

use std::time::Duration as StdDuration;

use axum::http::{Method, StatusCode, header};
use common::rest::{on_both_databases, on_postgres};
use common::{Answer, Browser, Signing, URL, signer, signing};
use serde_json::{Value, json};
use signxline_api::entry;
use signxline_api::write::{Change, Retry, Target, Writer, write_envelope};
use signxline_core::EnvelopeId;
use signxline_core::envelope::{Action, RecipientStatus, apply};
use time::Duration;

/// Someone who signs in the sender's own app.
fn embedded(id: u32, order: u32) -> Value {
    let mut signer = signer(id, order);
    signer["clientUserId"] = format!("c{id}").into();
    signer
}

/// The path of a view of recipient 1, asked for with `more`.
async fn ask(s: &Signing, envelope: EnvelopeId, more: Value) -> String {
    let mut body = json!({
        "authenticationMethod": "None",
        "clientUserId": "c1",
        "email": "signer1@example.test",
        "returnUrl": "https://app.example/back?s=1",
        "userName": "Signer 1",
    });
    for (name, value) in more.as_object().unwrap() {
        body[name] = value.clone();
    }
    let path = format!("/envelopes/{envelope}/views/recipient");
    let made = s.rest(Method::POST, &path, &body).await;
    let url = made["url"].as_str().unwrap();
    url.strip_prefix(URL)
        .expect("it is on signing.url")
        .to_owned()
}

fn token(path: &str) -> &str {
    path.strip_prefix("/signing/view/").unwrap()
}

async fn get(s: &Signing, path: &str) -> Answer {
    s.page(Method::GET, path, None, None).await
}

/// The sources of the page's one `frame-ancestors`.
fn framed_by(page: &Answer) -> String {
    let mut policies = page.headers.get_all(header::CONTENT_SECURITY_POLICY).iter();
    let policy = policies.next().unwrap().to_str().unwrap();
    assert!(policies.next().is_none());
    let mut found = policy
        .split(';')
        .filter_map(|part| part.trim().strip_prefix("frame-ancestors "));
    let sources = found.next().expect(policy).to_owned();
    assert!(found.next().is_none(), "{policy}");
    assert!(policy.starts_with("default-src 'none'; "), "{policy}");
    sources
}

async fn an_old_event_is_replaced() {
    let s = signing().await;
    let envelope = s.sent(vec![embedded(1, 1)]).await;
    let back = json!({"returnUrl": "https://app.example/back?event=x&s=1"});
    let view = ask(&s, envelope, back).await;
    s.enter("view", token(&view)).await;
    assert_eq!(
        s.open("view", token(&view)).await.body,
        json!({"redirect": "https://app.example/back?s=1&event=ttl_expired"})
    );
}

async fn frame_ancestors() {
    let s = signing().await;
    let envelope = s.sent(vec![embedded(1, 1)]).await;
    for (given, wanted) in [
        (json!([]), "'none'"),
        (json!(["https://a.test"]), "https://a.test"),
        (
            json!(["HTTPS://A.test:443", "https://b.test:8443"]),
            "https://a.test https://b.test:8443",
        ),
    ] {
        let more = json!({
            "frameAncestors": given,
            "messageOrigins": ["https://other.test"],
            "xFrameOptions": "allow_from",
            "xFrameOptionsAllowFromUrl": "https://other.test",
        });
        let view = ask(&s, envelope, more).await;
        assert_eq!(framed_by(&get(&s, &view).await), wanted);
        let browser = s.enter("view", token(&view)).await;
        // It leaves inside its frame: once it is used, and at a reload.
        assert_eq!(framed_by(&get(&s, &view).await), wanted);
        let reload = format!("/signing/s/{}", browser.id);
        assert_eq!(framed_by(&get(&s, &reload).await), wanted);
    }
    for path in ["/signing/view/x", "/s/x", "/signing/s/x"] {
        assert_eq!(framed_by(&get(&s, path).await), "'none'", "{path}");
    }
    let nobodys = format!("/signing/s/{}", uuid::Uuid::new_v4());
    assert_eq!(framed_by(&get(&s, &nobodys).await), "'none'");
}

/// What is no origin in the database, however it got there, frames nothing.
async fn the_header_is_made_of_origins_only() {
    let s = signing().await;
    let envelope = s.sent(vec![embedded(1, 1)]).await;
    for bad in [
        "https://a.test; script-src *",
        "*",
        "https://a.test\r\nX: 1",
    ] {
        let view = s.view(envelope, &["https://b.test", bad]).await;
        let page = get(&s, &format!("/signing/view/{view}")).await;
        assert_eq!(framed_by(&page), "'none'");
    }
}

async fn opened_twice_and_late() {
    let s = signing().await;
    let envelope = s.sent(vec![embedded(1, 1)]).await;
    let spent = json!({"redirect": "https://app.example/back?s=1&event=ttl_expired"});
    let twice = ask(&s, envelope, json!({})).await;
    let in_time = ask(&s, envelope, json!({})).await;
    let late = ask(&s, envelope, json!({})).await;
    let before = s.trail(envelope).await;
    for view in [&twice, &in_time, &late] {
        for _ in 0..3 {
            let page = get(&s, view).await;
            assert!(!page.headers.contains_key(header::SET_COOKIE));
            assert_eq!(page.headers[header::CACHE_CONTROL], "no-store");
        }
    }
    assert_eq!(s.trail(envelope).await, before, "looking changes nothing");
    s.enter("view", token(&twice)).await;
    let again = s.open("view", token(&twice)).await;
    assert_eq!((again.status, &again.body), (StatusCode::OK, &spent));
    assert!(!again.headers.contains_key(header::SET_COOKIE));
    s.advance(Duration::minutes(5) - Duration::milliseconds(1));
    s.enter("view", token(&in_time)).await;
    s.advance(Duration::milliseconds(1));
    let answer = s.open("view", token(&late)).await;
    assert_eq!((answer.status, answer.body), (StatusCode::OK, spent));
    assert_eq!(s.count(envelope, "view_opened").await, 2);
}

/// Anyone can ask for a page: it must not wait for those who write, nor keep
/// them waiting.
async fn a_page_takes_no_lock() {
    let s = signing().await;
    let envelope = s.sent(vec![embedded(1, 1)]).await;
    let view = ask(&s, envelope, json!({"frameAncestors": ["https://a.test"]})).await;
    let browser = s.enter("view", token(&view)).await;
    let writes = s.env.store.begin().await.unwrap();
    for path in [view, format!("/signing/s/{}", browser.id)] {
        let page = tokio::time::timeout(StdDuration::from_secs(2), get(&s, &path));
        let page = page.await.expect("it waits for nobody");
        assert_eq!(framed_by(&page), "https://a.test");
    }
    writes.rollback().await.unwrap();
}

/// The recipient does `action`, through the core and the store: the signing
/// API has no way to finish yet (Plan 1.5 Tasks 6 and 7).
async fn act(s: &Signing, writer: &Writer, envelope: EnvelopeId, action: Action) {
    let target = Target::new(&s.state.api, writer, envelope, None);
    let done = write_envelope(&target, Retry::Fresh, |fresh| {
        let next = apply(&fresh.state(), &action, target.now).expect("the core allows it");
        Ok(Change::new(next, ()))
    });
    done.await.unwrap();
}

async fn writer(s: &Signing, browser: &Browser) -> Writer {
    let grant = s.grant(browser).await;
    let resumed = entry::resume(&s.state.api, grant.session, grant.secret_hash).await;
    resumed.unwrap()
}

async fn finished_is_read_only() {
    let s = signing().await;
    for how in ["signed", "voided"] {
        // The second keeps the envelope open after the first has signed.
        let envelope = s.sent(vec![embedded(1, 1), embedded(2, 1)]).await;
        if how == "signed" {
            let view = ask(&s, envelope, json!({})).await;
            let browser = s.enter("view", token(&view)).await;
            let signer = writer(&s, &browser).await;
            for action in [
                Action::Delivered { recipient_id: 1 },
                Action::Completed { recipient_id: 1 },
            ] {
                act(&s, &signer, envelope, action).await;
            }
            let first = s.recipients(envelope).await.remove(0);
            assert_eq!(first.status, RecipientStatus::Completed);
        } else {
            s.void(envelope).await;
        }
        let view = ask(&s, envelope, json!({})).await;
        let browser = s.enter("view", token(&view)).await;
        assert_eq!(browser.opened.body["state"]["step"], "read_only", "{how}");
        assert_eq!(s.look(&browser).await.body["step"], "read_only", "{how}");
        let reader = writer(&s, &browser).await;
        let target = Target::new(&s.state.api, &reader, envelope, None);
        entry::leave(&target).await.unwrap();
        let left = s.look(&browser).await;
        let back = "https://app.example/back?s=1&event=viewing_complete";
        let over = json!({"error": "session_over", "redirect": back});
        assert_eq!(left.body, over, "{how}");
    }
}

/// The view is of the person it was asked for.
async fn a_change_ends_the_view() {
    let s = signing().await;
    let envelope = s.sent(vec![embedded(1, 1)]).await;
    let view = ask(&s, envelope, json!({})).await;
    let mut other = embedded(1, 1);
    other["name"] = "Someone else".into();
    s.change(envelope, other).await;
    let answer = s.open("view", token(&view)).await;
    let back = "https://app.example/back?s=1&event=ttl_expired";
    assert_eq!(answer.body, json!({ "redirect": back }));
    // As a link of a mail it opens nothing either.
    let as_link = s.open("link", token(&view)).await;
    assert_eq!(as_link.error(), "unknown_link");
}

on_both_databases! {
    an_old_event_is_replaced,
    frame_ancestors,
    the_header_is_made_of_origins_only,
    opened_twice_and_late,
    a_page_takes_no_lock,
    finished_is_read_only,
    a_change_ends_the_view,
}
