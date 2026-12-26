mod common;
use axum::http::{Method, StatusCode};
use common::{account_path, env, on_both_databases, on_postgres};
use serde_json::json;
use signxline_api::routes::ROUTES;

const CREATE: &str = "Envelopes_PostEnvelopes";
const U: &str = "NOT_IMPLEMENTED_IN_THIS_RELEASE";

on_both_databases! {refuses_every_entry,malformed_precedes_write,}
async fn refuses_every_entry() {
    let e = env().await;
    let token = e.token_a(&e.sender_a).await;
    let path = account_path(e.a.id, "/envelopes");
    for body in [
        json!({"NOTIFICATION":{"useAccountDefaults":"true"}}),
        json!({"workflow":{"scheduledSending":{"rules":[{}]}}}),
        json!({"recipients":{"inPersonSigners":null}}),
        json!({"recipients":{"signers":[{"excludedDocuments":["1"]}]}}),
        json!({"recipients":{"carbonCopies":[{"BULKSENDV2RECIPIENT":true}]}}),
        json!({"customFields":{"textCustomFields":[{"name":"MailingListId","value":"1"}]}}),
    ] {
        let (status, _, v) = e
            .call(CREATE, Method::POST, &path, Some(&token), Some(&body))
            .await;
        assert_eq!(
            (status, &v["errorCode"]),
            (StatusCode::BAD_REQUEST, &json!(U)),
            "{body} {v}"
        );
    }
    assert_eq!(e.envelope_count().await, 0);
    let id = e
        .create_envelope(&token, &json!({"status":"created","emailSubject":"Draft"}))
        .await;
    for (op, rest) in [
        ("Envelopes_GetEnvelope", "?include=recipients,WoRkFlOw"),
        (
            "Documents_GetDocuments",
            "/documents?documents_by_userid=true",
        ),
        (
            "Documents_GetDocument",
            "/documents/1?documents_by_userid=TRUE",
        ),
    ] {
        let (_, v) = e
            .on_envelope((op, Method::GET), id, rest, &token, None)
            .await;
        assert_eq!(v["errorCode"], U, "{op} {v}");
    }
    for query in [
        "?folder_ids=draft,expiring_soon",
        "?folder_ids=draft&order_by=expire",
    ] {
        let (_, _, v) = e
            .call(
                "Envelopes_GetEnvelopes",
                Method::GET,
                &format!("{path}{query}"),
                Some(&token),
                None,
            )
            .await;
        assert_eq!(v["errorCode"], U, "{query} {v}");
    }
    for (op, m, rest, body) in [
        (
            "Envelopes_PutEnvelope",
            Method::PUT,
            "",
            json!({"TEMPLATEID":"unused","emailSubject":"Lost"}),
        ),
        (
            "Envelopes_PutEnvelope",
            Method::PUT,
            "",
            json!({"templateRoles":[{}]}),
        ),
        (
            "Envelopes_PutEnvelope",
            Method::PUT,
            "",
            json!({"compositeTemplates":[{}]}),
        ),
        (
            "Envelopes_PutEnvelope",
            Method::PUT,
            "",
            json!({"customFields":{"textCustomFields":[{"name":"mailingListId"}]}}),
        ),
        (
            "Recipients_PutRecipients",
            Method::PUT,
            "/recipients",
            json!({"signers":[{"bulkSendV2Recipient":true}]}),
        ),
        (
            "CustomFields_PutCustomFields",
            Method::PUT,
            "/custom_fields",
            json!({"textCustomFields":[{"name":"mailingListId"}]}),
        ),
        (
            "Envelopes_PutEnvelope",
            Method::PUT,
            "?resend_envelope=true",
            json!({"workflow":{"workflowStatus":"in_progress"}}),
        ),
        (
            "Recipients_PostRecipients",
            Method::POST,
            "/recipients",
            json!({"signers":[{"bulkSendV2Recipient":"true"}]}),
        ),
        (
            "CustomFields_PostCustomFields",
            Method::POST,
            "/custom_fields",
            json!({"listCustomFields":[{"name":"mailingListId"}]}),
        ),
    ] {
        let (_, v) = e.on_envelope((op, m), id, rest, &token, Some(&body)).await;
        assert_eq!(v["errorCode"], U, "{op} {v}");
    }
    assert_eq!(e.read_envelope(id).await.version, 1);
    let mut count = 0;
    for (method, path, op) in ROUTES {
        let name = op.operation_id();
        if !["BulkSendV2", "Notification", "EnvelopeWorkflow"]
            .iter()
            .any(|p| name.starts_with(p))
            && !name.ends_with("DocumentVisibility")
        {
            continue;
        }
        count += 1;
        assert!(signxline_api::fields::refused_feature(b"{}", *op).is_some());
        let path = path
            .split('/')
            .map(|s| if s.starts_with('{') { "1" } else { s })
            .collect::<Vec<_>>()
            .join("/");
        let body = json!({});
        let (status, _, v) = e
            .call(
                name,
                method.clone(),
                &account_path(e.a.id, &path),
                Some(&token),
                matches!(*method, Method::POST | Method::PUT).then_some(&body),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name} {v}");
        assert_eq!(v["errorCode"], U, "{name} {v}");
        if matches!(*method, Method::POST | Method::PUT) {
            let (_, _, bad) = e
                .call_bytes(
                    name,
                    method.clone(),
                    &account_path(e.a.id, &path),
                    Some(&token),
                    Some(("application/json".into(), b"{".to_vec())),
                )
                .await;
            assert_eq!(bad["errorCode"], "INVALID_REQUEST_BODY", "{name} {bad}");
        }
    }
    assert_eq!(count, 32);
}

async fn malformed_precedes_write() {
    let e = env().await;
    let token = e.token_a(&e.sender_a).await;
    for raw in [
        r#"{"notification":{"useAccountDefaults":true,"USEACCOUNTDEFAULTS":false}}"#,
        r#"{"workflow":{"status":true},"bad":}"#,
    ] {
        let (_, _, v) = e
            .call_bytes(
                CREATE,
                Method::POST,
                &account_path(e.a.id, "/envelopes"),
                Some(&token),
                Some(("application/json".into(), raw.as_bytes().to_vec())),
            )
            .await;
        assert_eq!(v["errorCode"], "INVALID_REQUEST_BODY");
    }
    assert_eq!(e.envelope_count().await, 0);
}
