//! The access code.

mod common;

use axum::http::{Method, StatusCode, header};
use common::{Browser, Signing, signer, signing};
use serde_json::{Value, json};
use signxline_core::envelope::RecipientStatus;
use signxline_core::{EnvelopeId, Secret};
use signxline_oauth::password::hash_password;
use signxline_store::CONNECT_DELIVER_KIND;
use time::Duration;

const BACK: &str = "https://app.example/back?s=1&event=";

/// A signer with an access code, and the token of their link.
async fn with_code(s: &Signing, code: &str) -> (EnvelopeId, String) {
    let mut ann = signer(1, 1);
    ann["accessCode"] = code.into();
    let envelope = s.sent(vec![ann]).await;
    (envelope, s.invitation().await)
}

#[tokio::test]
async fn nothing_before_the_code() {
    let s = signing().await;
    let (envelope, token) = with_code(&s, "right").await;
    let browser = s.enter("link", &token).await;
    let bare = json!({"step": "access_code", "idleSeconds": 1200});
    assert_eq!(browser.opened.body["state"], bare);
    assert_eq!(s.look(&browser).await.body, bare);
    assert_eq!(
        s.code(&browser, "wrong").await.body,
        json!({"error": "wrong_code"})
    );
    // Not even that it is over.
    s.void(envelope).await;
    assert_eq!(s.look(&browser).await.body, bare);
    let state = s.code(&browser, "right").await.body;
    assert_eq!(state["step"], "voided");
    assert!(state["sender"].is_object() && state["envelope"].is_object());
}

async fn wrong_four_times(s: &Signing, browser: &Browser) {
    for _ in 0..4 {
        let answer = s.code(browser, "wrong").await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN);
        assert_eq!(answer.body, json!({"error": "wrong_code"}));
    }
}

#[tokio::test]
async fn fifth_wrong_code_locks() {
    let s = signing().await;
    let (envelope, token) = with_code(&s, "right").await;
    let browser = s.enter("link", &token).await;
    wrong_four_times(&s, &browser).await;
    // 2027-01-15T08:00:00Z is the tests' start.
    let locked = json!({
        "step": "locked", "idleSeconds": 1200, "lockedUntil": "2027-01-15T08:15:00Z",
    });
    let fifth = s.code(&browser, "wrong").await;
    assert_eq!((fifth.status, &fifth.body), (StatusCode::OK, &locked));
    assert_eq!(s.look(&browser).await.body, locked);
    assert_eq!(s.code(&browser, "right").await.body, locked);
    assert_eq!(s.count(envelope, "access_code_failed").await, 5);
    assert_eq!(s.count(envelope, "recipient_locked").await, 1);
    assert_eq!(s.count(envelope, "access_code_accepted").await, 0);

    // In the sender's app the page goes back.
    let view = s.view(envelope, &[]).await;
    let embedded = s.enter("view", &view).await;
    let mut with_way = locked.clone();
    with_way["redirect"] = format!("{BACK}access_code_failed").into();
    assert_eq!(embedded.opened.body["state"], with_way);
    assert_eq!(s.look(&embedded).await.body, with_way);

    s.advance(Duration::minutes(15));
    assert_eq!(s.look(&browser).await.body["step"], "access_code");
    let state = s.code(&browser, "right").await.body;
    assert!(state["envelope"].is_object(), "{state}");
    assert_eq!(s.count(envelope, "access_code_accepted").await, 1);
}

/// Connect hears of the lock, once, not of each wrong code.
#[tokio::test]
async fn the_lock_is_announced_once() {
    let s = signing().await;
    let hook = json!({
        "configurationType": "custom",
        "name": "x",
        "urlToPublishTo": "https://hook.example/in",
        "allowEnvelopePublish": "true",
        "allUsers": "true",
        "events": ["recipient-authenticationfailed"],
        "eventData": {"version": "restv2.1"},
    });
    s.rest(Method::POST, "/connect", &hook).await;
    let messages = async || {
        let lease = std::time::Duration::from_secs(60);
        let claimed = s
            .env
            .store
            .claim_jobs("w", &[CONNECT_DELIVER_KIND], 20, lease);
        claimed.await.unwrap().len()
    };
    let (_, token) = with_code(&s, "right").await;
    let browser = s.enter("link", &token).await;
    wrong_four_times(&s, &browser).await;
    assert_eq!(messages().await, 0);
    assert_eq!(s.code(&browser, "wrong").await.body["step"], "locked");
    assert_eq!(messages().await, 1);
    s.code(&browser, "wrong").await;
    assert_eq!(messages().await, 0);

    // Once the envelope is over nobody waits for them; the lock holds.
    s.advance(Duration::minutes(1));
    let (envelope, token) = with_code(&s, "right").await;
    let browser = s.enter("link", &token).await;
    s.void(envelope).await;
    wrong_four_times(&s, &browser).await;
    assert_eq!(s.code(&browser, "wrong").await.body["step"], "locked");
    assert_eq!(messages().await, 0);
    assert_eq!(s.count(envelope, "recipient_locked").await, 1);
}

#[tokio::test]
async fn codes_ignore_case() {
    let s = signing().await;
    let (envelope, token) = with_code(&s, "AbC9").await;
    for (code, right) in [("aBc9", true), ("abc9", true), ("abc8", false)] {
        let browser = s.enter("link", &token).await;
        let answer = s.code(&browser, code).await;
        assert_eq!(answer.status == StatusCode::OK, right, "{code}");
    }
    // The recipient operations store it the same way.
    let mut ann = signer(1, 1);
    ann["accessCode"] = "XyZ".into();
    s.change(envelope, ann).await;
    let browser = s.enter("link", &token).await;
    assert_eq!(s.code(&browser, "xYz").await.status, StatusCode::OK);

    // One stored as it was typed, before codes were lower-cased.
    let old = hash_password(&Secret("AbC9".to_owned())).unwrap();
    s.set_first(envelope, |r| r.access_code_hash = Some(old))
        .await;
    let browser = s.enter("link", &token).await;
    assert_eq!(s.code(&browser, "aBc9").await.error(), "wrong_code");
    assert_eq!(s.code(&browser, "AbC9").await.status, StatusCode::OK);
}

/// Someone is put before the signer: whatever they ask, they wait.
#[tokio::test]
async fn not_your_turn_any_more() {
    let s = signing().await;
    let (envelope, token) = with_code(&s, "right").await;
    let browser = s.enter("link", &token).await;
    s.set_first(envelope, |r| r.status = RecipientStatus::Created)
        .await;
    let waiting = json!({"step": "waiting", "idleSeconds": 1200});
    for _ in 0..6 {
        let answer = s.code(&browser, "wrong").await;
        assert_eq!(
            (answer.status, answer.body),
            (StatusCode::OK, waiting.clone())
        );
    }
    assert_eq!(s.look(&browser).await.body, waiting);
    let again = s.enter("link", &token).await;
    assert_eq!(again.opened.body["state"], waiting);
    assert_eq!(s.count(envelope, "access_code_failed").await, 0);
    // None was counted: there are five again.
    s.set_first(envelope, |r| r.status = RecipientStatus::Sent)
        .await;
    s.advance(Duration::minutes(1));
    wrong_four_times(&s, &browser).await;
    assert_eq!(s.look(&browser).await.body["step"], "access_code");
}

#[tokio::test]
async fn ten_codes_a_minute_from_one_address() {
    let s = signing().await;
    let (_, token) = with_code(&s, "right").await;
    let browser = s.enter("link", &token).await;
    let right = s.code(&browser, "right").await;
    assert_eq!(right.status, StatusCode::OK);
    for _ in 0..9 {
        assert_eq!(s.code(&browser, "any").await.status, StatusCode::OK);
    }
    let refused = s.code(&browser, "any").await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused.body, json!({"error": "too_many_requests"}));
    assert_eq!(refused.headers[header::RETRY_AFTER], "6");
    s.advance(Duration::seconds(6));
    assert_eq!(s.code(&browser, "any").await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_code_that_is_none_is_refused() {
    let s = signing().await;
    let (envelope, token) = with_code(&s, "right").await;
    let browser = s.enter("link", &token).await;
    let path = format!("/signing/api/sessions/{}/access-code", browser.id);
    for body in [json!({}), json!({"code": 1}), Value::Null] {
        let answer = s
            .page(Method::POST, &path, Some(&browser.cookie), Some(&body))
            .await;
        assert_eq!(answer.body, json!({"error": "invalid_value"}));
    }
    assert_eq!(s.count(envelope, "access_code_failed").await, 0);
}
