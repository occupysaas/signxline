use crate::common::{
    Browser, Signing,
    rest::{
        inline_doc,
        pdf::{Page, pdf},
    },
    signer, signing,
};
use axum::http::Method;
use serde_json::json;
use signxline_core::visibility::AccessPair;
use signxline_store::WorkflowRow;
pub async fn setup() -> (Signing, Browser, signxline_core::EnvelopeId) {
    let (s, id) = prepared().await;
    let b = s.enter("link", &s.invitation().await).await;
    (s, b, id)
}
pub async fn prepared() -> (Signing, signxline_core::EnvelopeId) {
    let s = signing().await;
    let mut who = signer(1, 1);
    who["tabs"] = json!({"textTabs":[{"documentId":"1","pageNumber":"1","xPosition":"10","yPosition":"10","required":"false"}]});
    let bytes = pdf(&[Page::empty([0., 0., 612., 792.])]);
    let body = json!({
        "status":"sent","emailSubject":"Lease",
        "documents":[inline_doc(1,&bytes),inline_doc(2,&bytes)],
        "recipients":{"signers":[who]}
    });
    let made = s.rest(Method::POST, "/envelopes", &body).await;
    let id = made["envelopeId"].as_str().unwrap().parse().unwrap();
    let g = s.recipients(id).await[0].recipient_id_guid;
    let e = &s.env;
    let row = WorkflowRow {
        account_id: e.a.id,
        envelope_id: id,
        generation: 1,
        definition: json!({"version":1}),
        phase: "draft".into(),
        current_step_id: None,
        manual_hold: false,
        schedule_ready: false,
        armed_at: None,
        send_due: None,
        released_at: None,
        expires_at: None,
        notification: Some(json!({"version":1})),
        visibility_enabled: true,
        failure_code: None,
    };
    // Seed the frozen matrix in one transaction, before restoring send intent.
    let sent = e.read_envelope(id).await;
    let mut draft = sent.clone();
    draft.sent_at = None;
    draft.status = signxline_core::envelope::EnvelopeStatus::Created;
    let mut tx = e.store.begin().await.unwrap();
    assert!(
        tx.update_envelope_if_version(e.a.id, &e.admin_viewer(), &draft, sent.version)
            .await
            .unwrap()
    );
    tx.put_workflow(&row).await.unwrap();
    tx.replace_access(
        e.a.id,
        id,
        &[1, 2].map(|document_id| AccessPair {
            recipient_guid: g,
            document_id,
            allowed: document_id == 1,
            excluded: document_id == 2,
            explicit_visible: None,
        }),
    )
    .await
    .unwrap();
    assert!(
        tx.update_with_policy(
            e.a.id,
            &e.admin_viewer(),
            &sent,
            sent.version + 1,
            Some(&WorkflowRow {
                generation: 2,
                phase: "routing".into(),
                released_at: Some(1),
                ..row
            })
        )
        .await
        .unwrap()
    );
    tx.commit().await.unwrap();
    (s, id)
}
