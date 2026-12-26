mod common;
use common::rest::{
    inline_doc, on_both_databases, on_postgres,
    pdf::{Page, pdf},
};
use signxline_core::visibility::AccessPair;
use signxline_store::WorkflowRow;
on_both_databases! {overview_is_filtered,revision_matches_finish,cache_is_scoped,foreign_value,}
use axum::http::{Method, StatusCode};
use common::{Answer, Browser, Signing, signer, signing};
use serde_json::{Value, json};

async fn call(s: &Signing, b: &Browser, path: &str, body: Option<Value>) -> Answer {
    s.page(
        if body.is_some() {
            Method::POST
        } else {
            Method::GET
        },
        &format!("/signing/api/sessions/{}{path}", b.id),
        Some(&b.cookie),
        body.as_ref(),
    )
    .await
}
async fn save(s: &Signing, b: &Browser, f: &str, seq: u64, v: &str) -> Answer {
    s.page(
        Method::PUT,
        &format!("/signing/api/sessions/{}/values/{f}", b.id),
        Some(&b.cookie),
        Some(&json!({"seq":seq,"value":v})),
    )
    .await
}
async fn setup() -> (Signing, Browser, signxline_core::EnvelopeId) {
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
    let mut tx = e.store.begin().await.unwrap();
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
    tx.put_workflow(&WorkflowRow {
        generation: 2,
        phase: "routing".into(),
        ..row
    })
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let b = s.enter("link", &s.invitation().await).await;
    (s, b, id)
}
async fn fields(s: &Signing, b: &Browser) -> Value {
    let res = call(s, b, "/continue", Some(json!({}))).await;
    assert_eq!(res.body["step"], "fields", "{res:?}");
    call(s, b, "/content", None).await.body
}
async fn overview_is_filtered() {
    let (s, b, _) = setup().await;
    let docs = &b.opened.body["state"]["envelope"]["documents"];
    assert_eq!(docs[0]["pages"], 1);
    assert_eq!(docs.as_array().unwrap().len(), 1);
    let c = fields(&s, &b).await;
    for v in [c, s.look(&b).await.body] {
        assert!(!v.to_string().contains("doc2.pdf"));
    }
}
async fn revision_matches_finish() {
    let (s, b, _) = setup().await;
    let c = fields(&s, &b).await;
    assert_eq!(c["documents"].as_array().unwrap().len(), 1);
    let f = c["fields"][0]["id"].as_str().unwrap();
    assert!(save(&s, &b, f, 1, "yes").await.status.is_success());
    let res = call(
        &s,
        &b,
        "/finish",
        Some(json!({"revision":c["revision"],"values":{(f):"yes"}})),
    )
    .await;
    assert_eq!(res.body["step"], "done", "{res:?}");
    assert!(!res.body.to_string().contains("doc2.pdf"));
}
async fn cache_is_scoped() {
    let (s, b, id) = setup().await;
    fields(&s, &b).await;
    assert!(
        signxline_api::pages::page_image_of(&s.env.api, &s.env.a, id, 2, 1, 480)
            .await
            .is_ok()
    );
    let grant = s.grant(&b).await;
    assert!(
        signxline_api::pages::document_text(&s.env.api, &s.env.a, id, 2, 1)
            .await
            .is_ok()
    );
    assert!(
        signxline_api::pages::document_text(&s.env.api, &s.env.a, grant, 2, 1)
            .await
            .is_err()
    );
    assert!(
        signxline_api::pages::page_image_of(&s.env.api, &s.env.a, grant, 2, 1, 480)
            .await
            .is_err()
    );
    for path in ["text", "image?width=480"] {
        let get = |d| format!("/documents/{d}/pages/1/{path}");
        let hidden = call(&s, &b, &get(2), None).await;
        let absent = call(&s, &b, &get(3), None).await;
        assert_eq!(hidden.status, StatusCode::NOT_FOUND);
        assert_eq!((hidden.status, hidden.body), (absent.status, absent.body));
        assert_eq!(hidden.headers["cache-control"], "private, no-store");
    }
}
async fn foreign_value() {
    let (s, b, _) = setup().await;
    fields(&s, &b).await;
    let id = uuid::Uuid::new_v4().to_string();
    assert_eq!(save(&s, &b, &id, 1, "no").await.error(), "invalid_value");
    assert_eq!(
        call(&s, &b, &format!("/signatures/{id}"), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}
