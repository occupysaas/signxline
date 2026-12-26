mod common;
use axum::{
    body::{Body, to_bytes},
    http::{Method, Request},
};
use common::{
    REST_HOST, account_path, env_pdf, inline_doc, on_both_databases, on_postgres,
    pdf::{Page, pdf},
    person,
};
use serde_json::{Value, json};

use tower::ServiceExt;
on_both_databases! {incomplete_draft,draft_patch,viewer_scope,eg040,}

async fn draft() -> (common::Env, String, signxline_core::EnvelopeId) {
    let e = env_pdf().await;
    let token = e.token_a(&e.sender_a).await;
    let mut who = person(1, 1);
    who["tabs"] = json!({"textTabs":[{"documentId":"1","pageNumber":"1","xPosition":"10","yPosition":"10","tabLabel":"Lease","value":"Private"}]});
    let id=e.create_envelope(&token,&json!({"EnforceSignerVisibility":"true","status":"created","emailSubject":"Private","documents":[inline_doc(1,&pdf(&[Page::with_text("First")])),inline_doc(2,&pdf(&[Page::with_text("Second")]))],"recipients":{"signers":[who,person(2,1)]}})).await;
    (e, token, id)
}
async fn draft_patch() {
    let (e, token, id) = draft().await;
    let people = e.read_recipients(id).await;
    let one = "/recipients/1/document_visibility";
    for extra in [
        json!({"rights":"read"}),
        json!({"errorDetails":null}),
        json!({"VISIBLE":true}),
    ] {
        let mut pair = json!({"documentId":"2","visible":false});
        pair.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let (code, result) = e
            .on_envelope(
                ("Recipients_PutRecipientDocumentVisibility", Method::PUT),
                id,
                one,
                &token,
                Some(&json!({"documentVisibility":[pair]})),
            )
            .await;
        assert_eq!(code, 400, "{result}");
    }
    let patch = json!({"documentVisibility":[{"documentId":"2","visible":"false"}]});
    let (code, result) = e
        .on_envelope(
            ("Recipients_PutRecipientDocumentVisibility", Method::PUT),
            id,
            one,
            &token,
            Some(&patch),
        )
        .await;
    assert_eq!(code, 200, "{result}");
    let invalid = json!({"documentVisibility":[{"recipientId":"1","documentId":"2","visible":"true"},{"recipientId":"1","documentId":"1","visible":"false"}]});
    let (code, result) = e
        .on_envelope(
            ("Recipients_PutRecipientsDocumentVisibility", Method::PUT),
            id,
            "/recipients/document_visibility",
            &token,
            Some(&invalid),
        )
        .await;
    assert_eq!(code, 400, "{result}");
    let (_, result) = e
        .on_envelope(
            ("Recipients_GetRecipientDocumentVisibility", Method::GET),
            id,
            one,
            &token,
            None,
        )
        .await;
    assert_eq!(
        result["documentVisibility"][1]["visible"], "false",
        "{result}"
    );
    let tabs = json!({"signHereTabs":[{"anchorString":"Second"}]});
    let (code, result) = e
        .on_envelope(
            ("Recipients_PostRecipientTabs", Method::POST),
            id,
            "/recipients/2/tabs",
            &token,
            Some(&tabs),
        )
        .await;
    assert!(code.is_success(), "{result}");
    let show = json!({"documentVisibility":[{"recipientId":"1","documentId":"2","visible":true}]});
    let (code, result) = e
        .on_envelope(
            ("Recipients_PutRecipientsDocumentVisibility", Method::PUT),
            id,
            "/recipients/document_visibility",
            &token,
            Some(&show),
        )
        .await;
    assert_eq!(code, 200, "{result}");
    assert_eq!(
        result["documentVisibility"][1]["visible"], "false",
        "{result}"
    );
    for (status, phase) in [("created", "draft"), ("sent", "routing")] {
        let body = if status == "created" {
            json!({"emailSubject":"Changed"})
        } else {
            json!({"status":"sent"})
        };
        let (code, response) = e
            .on_envelope(
                ("Envelopes_PutEnvelope", Method::PUT),
                id,
                "",
                &token,
                Some(&body),
            )
            .await;
        assert_eq!(code, 200, "{response}");
        let mut tx = e.store.begin().await.unwrap();
        let pairs = tx.read_access(e.a.id, id).await.unwrap();
        assert_eq!(pairs.len(), 4);
        assert!(pairs.iter().all(|p| p.allowed
            == (p.document_id
                == if p.recipient_guid == people[0].recipient_id_guid {
                    1
                } else {
                    2
                })));
        let policy = tx.workflow(e.a.id, id).await.unwrap().unwrap();
        assert_eq!(policy.phase, phase);
        if phase == "routing" {
            assert!(
                tx.replace_access(e.a.id, id, policy.generation, &[])
                    .await
                    .is_err()
            );
        }
        tx.rollback().await.unwrap();
    }
    let (_, result) = e
        .on_envelope(
            ("Recipients_PutRecipientDocumentVisibility", Method::PUT),
            id,
            one,
            &token,
            Some(&patch),
        )
        .await;
    assert_eq!(result["errorCode"], "ENVELOPE_INVALID_STATUS");
}
async fn viewer_scope() {
    let (e, owner, id) = draft().await;
    let admin = e.token_a(&e.admin_a).await;
    let other = e.other_sender().await;
    for token in [&owner, &admin, &other] {
        let allowed = token != &other;
        let path = account_path(
            e.a.id,
            &format!(
                "/envelopes?envelope_ids={id}&count=1&start_position=0&include=documents,recipients"
            ),
        );
        let (code, _, bytes) = e
            .send(REST_HOST, Method::GET, &path, Some(token), None)
            .await;
        let list: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(code, 200, "{list}");
        assert_eq!(list["totalSetSize"], if allowed { "1" } else { "0" });
        assert_eq!(
            list["envelopes"].as_array().unwrap().len(),
            usize::from(allowed)
        );
        for tail in [
            "?include=documents,recipients",
            "/form_data",
            "/documents/1",
        ] {
            let path = account_path(e.a.id, &format!("/envelopes/{id}{tail}"));
            let req = Request::builder()
                .uri(path)
                .header("host", REST_HOST)
                .header("authorization", format!("Bearer {token}"))
                .header("content-transfer-encoding", "base64")
                .body(Body::empty())
                .unwrap();
            let response = e.app.clone().oneshot(req).await.unwrap();
            let code = response.status();
            let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            if !allowed {
                assert_eq!(
                    serde_json::from_slice::<Value>(&bytes).unwrap()["errorCode"],
                    "ENVELOPE_DOES_NOT_EXIST"
                );
            } else {
                assert_eq!(code, 200, "{bytes:?}");
                if tail == "/documents/1" {
                    use base64::{Engine, engine::general_purpose::STANDARD};
                    assert_eq!(bytes, STANDARD.encode(pdf(&[Page::with_text("First")])));
                } else {
                    assert!(
                        String::from_utf8_lossy(&bytes).contains("Private"),
                        "{bytes:?}"
                    );
                }
            }
        }
    }
}
async fn eg040() {
    let e = env_pdf().await;
    let token = e.token_a(&e.sender_a).await;
    let mut who = person(1, 1);
    who["tabs"] = json!({"signHereTabs":[{"anchorString":"SignHere"}]});
    // Some clients send the numbers as numbers.
    let mut cc = person(3, 2);
    cc["excludedDocuments"] = json!([2]);
    let id=e.create_envelope(&token,&json!({"enforceSignerVisibility":"true","status":"sent","emailSubject":"Lease","documents":[inline_doc(1,&pdf(&[Page::with_text("SignHere")])),inline_doc(2,&pdf(&[Page::with_text("Other")]))],"recipients":{"signers":[who,person(2,1)],"carbonCopies":[cc]}})).await;
    for (r, want) in [
        (1, ["true", "true"]),
        (2, ["false", "true"]),
        (3, ["true", "false"]),
    ] {
        let (code, v) = e
            .on_envelope(
                ("Recipients_GetRecipientDocumentVisibility", Method::GET),
                id,
                &format!("/recipients/{r}/document_visibility"),
                &token,
                None,
            )
            .await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(
            v["documentVisibility"],
            json!([{"recipientId":r.to_string(),"documentId":"1","visible":want[0]},{"recipientId":r.to_string(),"documentId":"2","visible":want[1]}])
        );
    }
}

async fn incomplete_draft() {
    let e = env_pdf().await;
    let token = e.token_a(&e.sender_a).await;
    let id=e.create_envelope(&token,&json!({"status":"created","enforceSignerVisibility":true,"recipients":{"signers":[person(1,1)]}})).await;
    let (code, result) = e
        .on_envelope(
            ("Recipients_GetRecipientDocumentVisibility", Method::GET),
            id,
            "/recipients/1/document_visibility",
            &token,
            None,
        )
        .await;
    assert_eq!(code, 200, "{result}");
    assert_eq!(result["documentVisibility"], json!([]));
}
