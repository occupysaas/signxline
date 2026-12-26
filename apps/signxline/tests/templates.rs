//! Native templates enter through the ordinary document and recipient APIs.
mod common;

use axum::body::{Body, to_bytes};
use axum::http::{Method, Request, StatusCode};
use base64::{Engine, engine::general_purpose::STANDARD};
use common::rest::{Rest, page, rest};
use serde_json::{Value, json};
use signxline::server::{api_state, router};
use signxline_api::complete::{complete, verify};
use signxline_pdf::{Document, RenderSize};
use signxline_store::SealedKind;
use signxline_templates::{Rendered, Values, parse, render};
use time::OffsetDateTime;
use tower::ServiceExt;

fn contract(e: &Rest, width: u32) -> Rendered {
    let content: Vec<_> = [
        json!({"role":"a","id":"legal_name","kind":"name","width":width}),
        json!({"role":"a","id":"terms","kind":"checkbox","required":true,"label":"Accept terms?"}),
        json!({"role":"a","id":"extras","kind":"checkbox","label":"Order extras?"}),
        json!({"role":"a","id":"remarks","kind":"text","required":false,"label":"Comments"}),
        json!({"role":"a","id":"approval","kind":"sign"}),
        json!({"role":"b","id":"city","kind":"text","label":"Where?"}),
    ]
    .into_iter()
    .map(|attrs| json!({"type":"paragraph","content":[{"type":"spot","attrs":attrs}]}))
    .collect();
    let template = json!({"format":"signxline-template","version":1,"title":"Order","language":"en","page":{"size":"letter"},
        "roles":[{"id":"a","name":"Buyer"},{"id":"b","name":"Seller"}],"variables":[],
        "body":{"type":"doc","content":content}});
    let filled = parse(template.to_string().as_bytes())
        .unwrap()
        .fill(&Values::new())
        .unwrap();
    render(&filled, e.app.fonts().unwrap(), OffsetDateTime::UNIX_EPOCH).unwrap()
}
const PEOPLE: [(&str, &str); 2] = [("a", "Purchasing Department"), ("b", "Sales")];
fn envelope(r: &Rendered, status: &str) -> Value {
    let tabs = r.tabs_json("1");
    let signers:Vec<_>=PEOPLE.iter().enumerate().map(|(i,&(role,name))|json!({
        "recipientId":(i+1).to_string(),"clientUserId":role,"name":name,"email":format!("{role}@example.test"),"tabs":tabs[role]
    })).collect();
    json!({"status":status,"emailSubject":"Order","recipients":{"signers":signers},
        "documents":[{"documentId":"1","name":"order.pdf","documentBase64":STANDARD.encode(&r.pdf)}]})
}

#[tokio::test]
async fn refuses_a_name_that_cannot_fit() {
    let e = rest(|_| {}).await;
    let (status, body) = e
        .send(
            Method::POST,
            "/envelopes",
            envelope(&contract(&e, 24), "sent"),
        )
        .await;
    assert!(
        status.is_client_error() && body.to_string().contains("legal_name"),
        "{status} {body}"
    );
}

async fn sign(e: &Rest, path: &str, r: &Rendered, role: &str, name: &str) {
    let view = e
        .call(
            Method::POST,
            &format!("{path}/views/recipient"),
            json!({
                "authenticationMethod":"Password","clientUserId":role,"userName":name,
                "email":format!("{role}@example.test"),"returnUrl":"https://app.example/"
            }),
        )
        .await;
    let token = view["url"].as_str().unwrap().rsplit('/').next().unwrap();
    let http = router(e.app.clone(), &common::render_setup());
    let sessions = "/signing/api/sessions";
    let (_, cookie, opened) = page(
        &http,
        Method::POST,
        sessions,
        "",
        json!({"kind":"view","token":token}),
    )
    .await;
    let own = format!("{sessions}/{}", opened["id"].as_str().expect("opened"));
    let go = page(
        &http,
        Method::POST,
        &format!("{own}/continue"),
        &cookie,
        json!({}),
    )
    .await;
    assert_eq!(go.2["step"], "fields", "{go:?}");
    let (_, _, c) = page(
        &http,
        Method::GET,
        &format!("{own}/content"),
        &cookie,
        Value::Null,
    )
    .await;
    let mut values = json!({});
    let fields = c["fields"].as_array().unwrap();
    let spots: Vec<_> = r.spots.iter().filter(|s| s.role == role).collect();
    assert_eq!(fields.len(), spots.len());
    for (f, s) in fields.iter().zip(spots) {
        assert_eq!(f["label"], s.label.as_ref().unwrap_or(&s.id).as_str());
        let p = &f["places"][0];
        for (key, n) in [
            ("page", s.page),
            ("x", s.x),
            ("y", s.y),
            ("width", s.width),
            ("height", s.height),
        ] {
            assert_eq!(p[key].as_f64(), Some(n as f64), "{f}");
        }
        let id = f["id"].as_str().unwrap();
        values[id] = match s.id.as_str() {
            "approval" => {
                let mut png = vec![];
                png::Encoder::new(&mut png, 3, 1)
                    .write_header()
                    .unwrap()
                    .write_image_data(&[0, 0, 0])
                    .unwrap();
                let req =
                    Request::post(format!("{own}/signatures/signature?method=typed&font=Test"))
                        .header("host", "localhost:8080")
                        .header("origin", "http://localhost:8080")
                        .header("cookie", &cookie)
                        .header("x-signxline-signing", "1")
                        .header("content-type", "image/png")
                        .body(Body::from(png))
                        .unwrap();
                let res = http.clone().oneshot(req).await.unwrap();
                assert_eq!(res.status(), StatusCode::CREATED);
                let image: Value =
                    serde_json::from_slice(&to_bytes(res.into_body(), 1024).await.unwrap())
                        .unwrap();
                json!({"adopted":image["id"]})
            }
            "legal_name" | "extras" => continue,
            "terms" => json!(true),
            "remarks" => json!(""),
            "city" => json!("London"),
            _ => panic!(),
        };
    }
    let path = format!("{own}/finish");
    let finish = |values: Value| {
        page(
            &http,
            Method::POST,
            &path,
            &cookie,
            json!({"revision":c["revision"],"values":values}),
        )
    };
    if role == "b" {
        assert!(finish(json!({})).await.0.is_client_error());
    }
    let done = finish(values).await;
    assert_eq!(done.2["step"], "done", "{done:?}");
}

async fn round_trip(status: &str) {
    let e = rest(|_| {}).await;
    e.call(
        Method::PUT,
        "/consumer_disclosure/en",
        json!({"enableEsign":"false"}),
    )
    .await;
    let r = contract(&e, 240);
    let made = e
        .call(Method::POST, "/envelopes", envelope(&r, status))
        .await;
    let id = serde_json::from_value(made["envelopeId"].clone()).unwrap();
    let path = format!("/envelopes/{id}");
    if status == "created" {
        e.call(Method::PUT, &path, json!({"status":"sent"})).await;
    }
    for (role, name) in PEOPLE {
        sign(&e, &path, &r, role, name).await;
    }
    let api = api_state(&e.app, &common::render_setup());
    let seal = e.app.seal().unwrap();
    complete(&api, id, &seal.keys, e.app.fonts().unwrap(), seal)
        .await
        .unwrap();
    verify(&*e.app.store, &api.blobs, id).await.unwrap();
    let mut tx = e.app.store.begin().await.unwrap();
    let file = tx
        .sealed_files(id)
        .await
        .unwrap()
        .into_iter()
        .find(|f| f.kind == SealedKind::Document)
        .unwrap();
    let meta = tx
        .get_blob_meta(e.account, file.blob)
        .await
        .unwrap()
        .unwrap();
    tx.rollback().await.unwrap();
    let bytes = api.blobs.get(&e.owner, &meta).await.unwrap();
    let signed = Document::open(bytes).unwrap();
    assert!(signed.has_signatures().unwrap());
    let size = RenderSize::Scale(2.);
    let before = Document::open(r.pdf).unwrap().render(1, size).unwrap();
    let after = signed.render(1, size).unwrap();
    assert_eq!((before.width, before.height), (after.width, after.height));
    let mut ink = vec![0; r.spots.len()];
    for (i, (a, b)) in before
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.rgba.as_chunks::<4>().0)
        .enumerate()
    {
        if a == b {
            continue;
        }
        let x = i as u32 % after.width;
        let y = i as u32 / after.width;
        let n = r
            .spots
            .iter()
            .position(|s| {
                (2 * s.x..2 * (s.x + s.width)).contains(&x)
                    && (2 * s.y..2 * (s.y + s.height)).contains(&y)
            })
            .unwrap_or_else(|| panic!("stray ink at {x},{y}"));
        ink[n] += 1;
    }
    assert_eq!(ink[3], 0);
    assert!(ink[2] > 0 && ink[1] > ink[2], "{ink:?}");
    for i in [0, 4, 5] {
        assert!(ink[i] > 0, "{ink:?}");
    }
}
#[tokio::test]
async fn send_now() {
    round_trip("sent").await;
}
#[tokio::test]
async fn send_draft() {
    round_trip("created").await;
}
