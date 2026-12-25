//! No tab value, tab label or anchor string in the logs when a Connect
//! receiver asks for `tabs` (Plan 1.4b Task 13a; spec §13): a message that
//! fails, is tried again and is delivered, with the log of every crate
//! captured at every level. A binary of its own: the metrics handle and the
//! log buffer are process-wide, and `logs_connect.rs` asserts counts of both.
//! The values are made by the test, per run, random enough that a match
//! means a leak. No assertion message prints a value or the log.

mod common;
#[path = "../../../crates/signxline-api/tests/common/pdf.rs"]
mod pdf;
#[path = "../../../crates/signxline-connect/tests/receiver/mod.rs"]
mod receiver;

use std::time::Duration;

use axum::http::{Method, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use common::rest::rest;
use receiver::{Got, Receiver};
use serde_json::{Value, json};
use signxline::server::serve;
use signxline::worker::handlers;
use signxline::{ServeRole, telemetry};
use tokio_util::sync::CancellationToken;

fn captured_log() -> String {
    let buf = tracing_test::internal::global_buf().lock().unwrap().clone();
    String::from_utf8_lossy(&buf).into_owned()
}

/// A value only this run sends: 32 hex digits.
fn token() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Waits up to 20 s for `r` to have `n` requests.
async fn wait_for(r: &Receiver, n: usize) -> Vec<Got> {
    for _ in 0..400 {
        let got = r.requests();
        if got.len() >= n {
            return got;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{} requests, not {n}", r.requests().len());
}

#[tokio::test]
#[tracing_test::traced_test]
async fn tabs_in_messages_log_no_values() {
    // Installed before anything is counted.
    let metrics = telemetry::metrics_handle();
    let hook = Receiver::start(StatusCode::INTERNAL_SERVER_ERROR).await;
    let e = rest(|config| {
        config.connect.allow_private_targets = true;
        config.connect.timeout_secs = 3;
    })
    .await;
    let value = token();
    let label = token();
    let anchor = token();
    let configuration = json!({
        "configurationType": "custom",
        "name": "x",
        "urlToPublishTo": hook.url("/"),
        "allowEnvelopePublish": "true",
        "allUsers": "true",
        "events": ["envelope-sent"],
        "eventData": {"version": "restv2.1", "includeData": ["tabs"]},
    });
    e.call(Method::POST, "/connect", configuration).await;

    // The document shows the anchor in its text.
    let shown = pdf::pdf(&[pdf::Page::with_text(&format!("Sign {anchor} here"))]);
    let envelope = json!({
        "status": "sent",
        "documents": [{
            "documentId": "1", "name": "a.pdf", "documentBase64": STANDARD.encode(&shown),
        }],
        "recipients": {"signers": [{
            "recipientId": "1", "name": "Ann", "email": "ann@example.test",
            "tabs": {
                "signHereTabs": [{"anchorString": anchor}],
                "textTabs": [{
                    "documentId": "1", "pageNumber": "1",
                    "xPosition": "100", "yPosition": "200",
                    "tabLabel": label, "value": value,
                }],
            },
        }]},
    });
    e.call(Method::POST, "/envelopes", envelope).await;
    let envelopes = format!("/restapi/v2.1/accounts/{}/envelopes", e.account);

    let stop = CancellationToken::new();
    let jobs = handlers(&e.app.config.api);
    let run = serve(e.app.clone(), ServeRole::Worker, jobs, stop.clone());
    let workers = tokio::spawn(run);
    // The first attempt fails; the receiver then takes the next one.
    wait_for(&hook, 1).await;
    hook.answer(StatusCode::OK);
    wait_for(&hook, 2).await;
    let delivered = "signxline_connect_deliveries_total{result=\"delivered\"} 1";
    for _ in 0..400 {
        if metrics.render().contains(delivered) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    stop.cancel();
    workers.await.unwrap().unwrap();

    // The work happened: tried again, then delivered with the tabs.
    let rendered = metrics.render();
    assert!(rendered.contains(delivered), "{rendered}");
    let retried = "signxline_connect_deliveries_total{result=\"retried\"}";
    assert!(rendered.contains(retried), "{rendered}");
    let got = hook.requests();
    let body: Value = serde_json::from_slice(&got.last().unwrap().body).unwrap();
    assert_eq!(body["event"], "envelope-sent");
    assert!(body["retryCount"].as_u64() >= Some(1));
    let tabs = &body["data"]["envelopeSummary"]["recipients"]["signers"][0]["tabs"];
    let text = &tabs["textTabs"][0];
    assert!(text["value"] == value.as_str(), "no text tab's value");
    assert!(text["tabLabel"] == label.as_str(), "no text tab's label");
    let sign = &tabs["signHereTabs"][0];
    assert!(sign["anchorString"] == anchor.as_str(), "no anchor tab");

    // The capture saw this test's requests.
    let log = captured_log();
    let path = format!("path={envelopes}");
    assert!(
        log.lines()
            .any(|line| line.contains("request done") && line.contains(&path)),
        "no request line for the create"
    );

    // No value is in it, as it is or in base64.
    for (what, secret) in [
        ("the text tab's value", &value),
        ("the text tab's label", &label),
        ("the anchor string", &anchor),
    ] {
        for (shape, text) in [
            ("as is", secret.clone()),
            ("base64", STANDARD.encode(secret)),
        ] {
            assert!(
                !log.contains(text.as_str()),
                "{what} is in the log ({shape})"
            );
        }
    }
}
