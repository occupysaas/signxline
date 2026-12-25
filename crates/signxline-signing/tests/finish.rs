//! Signing decisions and saved answers.
mod common;
use common::rest::{on_both_databases, on_postgres};

on_both_databases! {
    ambiguous_answers,
    unfinished_values_stay_private,
    finish_twice_is_one_signature,
    finish_names_what_is_missing,
    decline_before_and_after_continue,
    later_and_back,
    only_a_small_png,
    the_adoption_shown_is_the_one_signed,
    cleared_values_are_signed,
    finish_writes_everything_or_nothing,
    another_revision_is_not_signed,
    a_session_that_ended_meanwhile,
    two_devices,
    either_order,
    bad_worker_replies,
    another_signer_declines,

}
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
async fn setup(tabs: Value) -> (Signing, signxline_core::EnvelopeId, Browser, Value) {
    let s = signing().await;
    let mut one = signer(1, 1);
    one["tabs"] = tabs;
    let id = s.sent(vec![one]).await;
    let b = s.enter("link", &s.invitation().await).await;
    assert_eq!(
        call(&s, &b, "/continue", Some(json!({}))).await.body["step"],
        "fields"
    );
    let c = call(&s, &b, "/content", None).await.body;
    (s, id, b, c)
}
fn text() -> Value {
    json!({"textTabs":[{"documentId":"1","pageNumber":"1","xPosition":"10","yPosition":"10","value":"old","required":"false"}]})
}
async fn finish_twice_is_one_signature() {
    let (s, id, b, c) = setup(text()).await;
    let field = c["fields"][0]["id"].as_str().unwrap();
    let finish = |v: Value| {
        call(
            &s,
            &b,
            "/finish",
            Some(json!({"revision":c["revision"],"values":{(field):v}})),
        )
    };
    let d = s
        .after_commit(2, finish(json!("two")), async {
            assert_eq!(finish(json!("one")).await.body["step"], "done");
        })
        .await;
    let (a, retry) = tokio::join!(finish(json!("one")), finish(json!("two")));
    let tabs = s
        .rest(
            Method::GET,
            &format!("/envelopes/{id}/recipients/1/tabs"),
            &json!({}),
        )
        .await;
    assert_eq!(tabs["textTabs"][0]["value"], "one");
    for r in [a, d, retry, finish(Value::Null).await] {
        assert_eq!(r.body["step"], "done", "{r:?}");
    }
    assert!(s.recipients(id).await[0].signed_hash.is_some());
    assert_eq!(s.count(id, "completed").await, 1);
}
async fn finish_names_what_is_missing() {
    let(s,id,b,c)=setup(json!({"signHereTabs":[{"documentId":"1","pageNumber":"1","xPosition":"10","yPosition":"10"}]})).await;
    for (rev, status) in [(json!("old"), 409), (c["revision"].clone(), 422)] {
        let r = call(&s, &b, "/finish", Some(json!({"revision":rev,"values":{}}))).await;
        assert_eq!(r.status, status);
        if status == 422 {
            assert_eq!(
                r.body,
                json!({"error":"missing_values","fields":[c["fields"][0]["id"]]})
            );
        }
    }
    assert!(s.recipients(id).await[0].signed_hash.is_none());
}
async fn decline_before_and_after_continue() {
    for go in [false, true] {
        common::rest::apart(async {
            let s = signing().await;
            let id = s.sent(vec![signer(1, 1)]).await;
            let b = s.enter("link", &s.invitation().await).await;
            if go {
                call(&s, &b, "/continue", Some(json!({}))).await;
            }
            let r = call(&s, &b, "/decline", Some(json!({"reason":"private reason"}))).await;
            assert_eq!(r.body["step"], "declined", "{r:?}");
            assert_eq!(
                s.recipients(id).await[0].decline_reason.as_deref(),
                Some("private reason")
            );
            assert!(!format!("{:?}", s.trail(id).await).contains("private reason"));
        })
        .await;
    }
}
async fn later_and_back() {
    let (s, id, b, c) = setup(text()).await;
    let f = c["fields"][0]["id"].as_str().unwrap();
    for (seq, status) in [(2, 204), (1, 409)] {
        let r = s
            .page(
                Method::PUT,
                &format!("/signing/api/sessions/{}/values/{f}", b.id),
                Some(&b.cookie),
                Some(&json!({"seq":seq,"value":null})),
            )
            .await;
        assert_eq!(r.status, status, "{r:?}");
        if status == 409 {
            assert_eq!(r.body, json!({"error":"behind","seq":2}));
        }
    }
    let adopted = upload(&s, &b, "signature", png(87)).await.body["id"].clone();
    assert!(adopted.is_string());
    assert_eq!(
        call(&s, &b, "/later", Some(json!({}))).await.status,
        StatusCode::OK
    );
    let next = s.enter("view", &s.view(id, &[]).await).await;
    let restored = call(&s, &next, "/content", None).await.body;
    assert_eq!(restored["values"][f], json!({"seq":2,"value":null}));
    assert_eq!(restored["adopted"]["signature"], adopted);
    let path = format!(
        "/signing/api/sessions/{}/signatures/{}",
        next.id,
        adopted.as_str().unwrap()
    );
    let r = s
        .request_raw(
            axum::http::Request::get(path)
                .header("host", common::HOST)
                .header("cookie", next.cookie)
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(r.status(), 200);
    assert_eq!(
        axum::body::to_bytes(r.into_body(), 1024).await.unwrap(),
        png(87)
    );
    assert_eq!(s.look(&b).await.status, 401);
}
async fn only_a_small_png() {
    let (s, _, b, _) = setup(text()).await;
    let mut truncated = png(7);
    truncated.pop();
    let mut animation = Vec::new();
    {
        let mut e = png::Encoder::new(&mut animation, 1, 1);
        e.set_animated(1, 0).unwrap();
        e.write_header().unwrap().write_image_data(&[1]).unwrap();
    }
    for bytes in [
        vec![0; 1024 * 1024 + 1],
        vec![0xff, 0xd8, 0xff],
        truncated,
        animation,
        png(0),
    ] {
        assert_eq!(
            upload(&s, &b, "signature", bytes).await.error(),
            "bad_image"
        );
    }
    for (w, h) in [(1601, 1), (1, 601), (60000, 60000)] {
        let mut bytes = Vec::new();
        {
            let e = png::Encoder::new(&mut bytes, w, h);
            drop(e.write_header().unwrap());
        }
        assert_eq!(
            upload(&s, &b, "signature", bytes).await.error(),
            "bad_image"
        );
    }
}
async fn cleared_values_are_signed() {
    let (s, id, b, c) = setup(text()).await;
    let field = c["fields"][0]["id"].as_str().unwrap();
    let r = call(
        &s,
        &b,
        "/finish",
        Some(json!({"revision":c["revision"],"values":{(field):null}})),
    )
    .await;
    assert_eq!(r.body["step"], "done");
    let tabs = s
        .rest(
            Method::GET,
            &format!("/envelopes/{id}/recipients/1/tabs"),
            &json!({}),
        )
        .await;
    assert_eq!(tabs["textTabs"][0]["status"], "signed", "{tabs}");
    assert_ne!(tabs["textTabs"][0]["value"], "old");
}
fn png(alpha: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut e = png::Encoder::new(&mut bytes, 1, 1);
        e.set_color(png::ColorType::Rgba);
        e.write_header()
            .unwrap()
            .write_image_data(&[10, 20, 30, alpha])
            .unwrap();
    }
    bytes
}
async fn upload(s: &Signing, b: &Browser, which: &str, bytes: Vec<u8>) -> Answer {
    s.request(
        axum::http::Request::post(format!(
            "/signing/api/sessions/{}/signatures/{which}?method=drawn",
            b.id
        ))
        .header("host", common::HOST)
        .header("origin", common::URL)
        .header("cookie", &b.cookie)
        .header("x-signxline-signing", "1")
        .header("content-type", "image/png")
        .body(axum::body::Body::from(bytes))
        .unwrap(),
    )
    .await
}
async fn the_adoption_shown_is_the_one_signed() {
    let(s,id,b,c)=setup(json!({"signHereTabs":[{"documentId":"1","pageNumber":"1","xPosition":"10","yPosition":"10"}]})).await;
    let f = c["fields"][0]["id"].as_str().unwrap();
    let finish = |image: Value| {
        call(
            &s,
            &b,
            "/finish",
            Some(json!({"revision":c["revision"],"values":{(f):{"adopted":image}}})),
        )
    };
    s.sent(vec![signer(2, 1)]).await;
    let stranger = s.enter("link", &s.invitation().await).await;
    call(&s, &stranger, "/continue", Some(json!({}))).await;
    let foreign = upload(&s, &stranger, "signature", png(99)).await;
    assert_eq!(foreign.status, 201);
    assert_eq!(
        finish(foreign.body["id"].clone()).await.error(),
        "invalid_value"
    );
    let a = upload(&s, &b, "signature", png(100)).await;
    assert_eq!(a.status, 201, "{a:?}");
    let wrong = upload(&s, &b, "initials", png(200)).await;
    assert_eq!(wrong.status, 201);
    assert_eq!(
        finish(wrong.body["id"].clone()).await.error(),
        "invalid_value"
    );
    let grant = s.grant(&b).await;
    let mut tx = s.env.store.begin().await.unwrap();
    let original = tx
        .adopted_signatures(&grant.at)
        .await
        .unwrap()
        .into_iter()
        .find(|row| row.id.to_string() == a.body["id"])
        .unwrap();
    tx.rollback().await.unwrap();
    let device = s.enter("view", &s.view(id, &[]).await).await;
    let newer = upload(&s, &device, "signature", png(255)).await;
    assert_eq!(newer.status, 201);
    assert_eq!(finish(a.body["id"].clone()).await.body["step"], "done");
    assert_eq!(s.count(id, "signature_adopted").await, 1);
    let mut tx = s.env.store.begin().await.unwrap();
    let rows = tx
        .tabs(s.env.a.id, &s.env.admin_viewer(), id, &Default::default())
        .await
        .unwrap();
    assert_eq!(rows[0].value, a.body["id"]);
    let rev = c["revision"].as_str().unwrap();
    let revision = std::array::from_fn(|i| u8::from_str_radix(&rev[i * 2..i * 2 + 2], 16).unwrap());
    let expected = signxline_core::fields::signed_hash(
        &revision,
        &[(
            f.parse().unwrap(),
            signxline_core::fields::Value::Adopted(original.id),
        )]
        .into(),
        &[(original.id, original.sha256)].into(),
    );
    tx.rollback().await.unwrap();
    assert_eq!(s.recipients(id).await[0].signed_hash, Some(expected));
}

async fn finish_writes_everything_or_nothing() {
    use std::sync::atomic::Ordering;
    let s = signing().await;
    let mut one = signer(1, 1);
    one["tabs"] = json!({"signHereTabs":[{"documentId":"1","pageNumber":"1","xPosition":"10","yPosition":"10"}]});
    let id = s.sent(vec![one, signer(2, 2)]).await;
    let b = s.enter("link", &s.invitation().await).await;
    call(&s, &b, "/continue", Some(json!({}))).await;
    let c = call(&s, &b, "/content", None).await.body;
    let f = c["fields"][0]["id"].as_str().unwrap();
    let image = upload(&s, &b, "signature", png(123)).await.body["id"].clone();
    let body = json!({"revision":c["revision"],"values":{(f):{"adopted":image}}});
    let before = s.trail(id).await;
    let rows = s.recipients(id).await;
    for n in 1..=20 {
        s.env.faults.fail_write.store(n, Ordering::SeqCst);
        let r = call(&s, &b, "/finish", Some(body.clone())).await;
        s.env.faults.fail_write.store(0, Ordering::SeqCst);
        if r.status == 200 {
            assert!(n >= 9);
            assert_eq!(s.count(id, "completed").await, 1);
            assert_eq!(s.count(id, "signature_adopted").await, 1);
            assert!(s.recipients(id).await[0].signed_hash.is_some());
            assert_eq!(s.mails().await[0].to, "signer2@example.test");
            return;
        }
        assert!(r.status.is_server_error(), "{n}: {r:?}");
        assert_eq!(s.trail(id).await, before);
        assert_eq!(s.recipients(id).await, rows);
        assert!(s.jobs().await.is_empty());
        let mut tx = s.env.store.begin().await.unwrap();
        let tabs = tx
            .tabs(s.env.a.id, &s.env.admin_viewer(), id, &Default::default())
            .await
            .unwrap();
        assert_eq!(tabs[0].original_value, None);
        tx.rollback().await.unwrap();
    }
    panic!("never finished")
}

async fn another_revision_is_not_signed() {
    let (s, id, b, c) = setup(text()).await;
    let request = call(
        &s,
        &b,
        "/finish",
        Some(json!({"revision":c["revision"],"values":{}})),
    );
    let r = s
        .after_commit(2, request, async {
            let mut tx = s.env.store.begin().await.unwrap();
            let viewer = s.env.admin_viewer();
            let mut tab = tx
                .tabs(s.env.a.id, &viewer, id, &Default::default())
                .await
                .unwrap()
                .remove(0);
            tab.position.as_mut().unwrap().x += 1;
            assert!(
                tx.update_tab(s.env.a.id, &viewer, id, &tab, signxline_store::Detach::No)
                    .await
                    .unwrap()
            );
            tx.commit().await.unwrap();
        })
        .await;
    assert_eq!(r.error(), "conflict", "{r:?}");
    assert!(s.recipients(id).await[0].signed_hash.is_none());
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

async fn a_session_that_ended_meanwhile() {
    for op in 0..3 {
        common::rest::apart(async {
            let (s, id, b, c) = setup(text()).await;
            let grant = s.grant(&b).await;
            let req = async {
                match op {
                    0 => {
                        call(
                            &s,
                            &b,
                            "/finish",
                            Some(json!({"revision":c["revision"],"values":{}})),
                        )
                        .await
                    }
                    1 => save(&s, &b, c["fields"][0]["id"].as_str().unwrap(), 1, "bad").await,
                    _ => upload(&s, &b, "signature", png(200)).await,
                }
            };
            let r = s
                .after_commit(2, req, async {
                    assert_eq!(call(&s, &b, "/later", Some(json!({}))).await.status, 200)
                })
                .await;
            assert_eq!(r.status, 401, "{r:?}");
            assert!(s.recipients(id).await[0].signed_hash.is_none());
            let mut tx = s.env.store.begin().await.unwrap();
            assert!(tx.saved_answers(&grant.at).await.unwrap().is_empty());
            assert!(tx.adopted_signatures(&grant.at).await.unwrap().is_empty());
            tx.rollback().await.unwrap();
        })
        .await;
    }
}

async fn two_devices() {
    let (s, id, b, c) = setup(text()).await;
    let other = s.enter("view", &s.view(id, &[]).await).await;
    let f = c["fields"][0]["id"].as_str().unwrap();
    for (device, seq, v) in [(&b, 1, "first"), (&other, 2, "private")] {
        assert_eq!(save(&s, device, f, seq, v).await.status, 204);
    }
    for path in ["form_data", "recipients/1/tabs"] {
        let rest = s
            .rest(Method::GET, &format!("/envelopes/{id}/{path}"), &json!({}))
            .await
            .to_string();
        assert!(!rest.contains("private") && rest.contains("old"), "{rest}");
    }
    assert_eq!(
        call(&s, &b, "/content", None).await.body["values"][f]["value"],
        "private"
    );
    assert_eq!(
        call(
            &s,
            &b,
            "/finish",
            Some(json!({"revision":c["revision"],"values":{(f):"first"}}))
        )
        .await
        .body["step"],
        "done"
    );
    assert_eq!(s.look(&other).await.body["step"], "done");
    let tabs = s
        .rest(
            Method::GET,
            &format!("/envelopes/{id}/recipients/1/tabs"),
            &json!({}),
        )
        .await;
    assert_eq!(tabs["textTabs"][0]["value"], "first");
}

async fn either_order() {
    for first in [true, false] {
        common::rest::apart(async {
            let s = signing().await;
            let id = s.sent(vec![signer(1, 1), signer(2, 2)]).await;
            let b = s.enter("link", &s.invitation().await).await;
            call(&s, &b, "/continue", Some(json!({}))).await;
            let c = call(&s, &b, "/content", None).await.body;
            let req = call(
                &s,
                &b,
                "/finish",
                Some(json!({"revision":c["revision"],"values":{}})),
            );
            if first {
                assert_eq!(req.await.body["step"], "done");
                s.void(id).await;
            } else {
                let r = s.after_commit(2, req, s.void(id)).await;
                assert_eq!(r.body["step"], "voided", "{r:?}");
            }
            assert_eq!(s.recipients(id).await[0].signed_hash.is_some(), first);
            assert_eq!(s.count(id, "completed").await, usize::from(first));
        })
        .await;
    }
}
async fn bad_worker_replies() {
    use common::rest::renderer::{ScriptedRenderer, empty_output, run_local};
    use signxline_api::render::{Call, RenderError, RenderFailure, Reply};
    let worker = ScriptedRenderer::new(|request| {
        if request.calls != [Call::Signature] {
            return Ok(run_local(request));
        }
        let mut out = empty_output();
        let mut damaged = png(5);
        damaged[32] ^= 1;
        let bad = if request.document == png(1) {
            RenderFailure::Aborted
        } else if request.document == png(2) {
            RenderFailure::Wall
        } else if request.document == png(3) {
            RenderFailure::Crashed {
                detail: "test".into(),
            }
        } else {
            let bytes = if request.document == png(4) {
                b"not a PNG".to_vec()
            } else if request.document == png(5) {
                damaged
            } else {
                let mut other = Vec::new();
                png::Encoder::new(&mut other, 2, 1)
                    .write_header()
                    .unwrap()
                    .write_image_data(&[42, 42])
                    .unwrap();
                other
            };
            out.replies.push(Reply::Rewritten(bytes.into()));
            return Ok(out);
        };
        Err(RenderError {
            at: 0,
            failure: bad,
        })
    });
    let s = common::signing_with(common::URL, |api| api.renderer = worker).await;
    s.sent(vec![signer(1, 1)]).await;
    let b = s.enter("link", &s.invitation().await).await;
    call(&s, &b, "/continue", Some(json!({}))).await;
    for n in 1..=6 {
        let answer = upload(&s, &b, "signature", png(n)).await;
        assert_eq!(answer.error(), "bad_image", "case {n}: {answer:?}");
    }
}

async fn another_signer_declines() {
    for first in [true, false] {
        common::rest::apart(async {
            let s = signing().await;
            let id = s.sent(vec![signer(1, 1), signer(2, 1)]).await;
            let mut mails = s.mails().await;
            mails.sort_by_key(|m| m.to.clone());
            let b = s.enter("link", &common::token_in(&mails[0])).await;
            let other = s.enter("link", &common::token_in(&mails[1])).await;
            call(&s, &b, "/continue", Some(json!({}))).await;
            let c = call(&s, &b, "/content", None).await.body;
            let req = call(
                &s,
                &b,
                "/finish",
                Some(json!({"revision":c["revision"],"values":{}})),
            );
            let decline = async {
                let r = call(
                    &s,
                    &other,
                    "/decline",
                    Some(json!({"reason":"secret reason"})),
                )
                .await;
                assert_eq!(r.body["step"], "declined");
            };
            if first {
                assert_eq!(req.await.body["step"], "done");
                decline.await;
            } else {
                let r = s.after_commit(2, req, decline).await;
                assert_eq!(r.body["step"], "declined", "{r:?}");
            }
            assert_eq!(s.recipients(id).await[0].signed_hash.is_some(), first);
            let notices = s.mails().await;
            assert!(notices.iter().any(|m| m.to.starts_with("admin")));
            for m in notices {
                assert_eq!(m.text.contains("secret reason"), m.to.starts_with("admin"));
            }
        })
        .await;
    }
}

async fn ambiguous_answers() {
    let (s, id, b, c) = setup(text()).await;
    let f = c["fields"][0]["id"].as_str().unwrap();
    let other = f.replace('-', "");
    let r = call(
        &s,
        &b,
        "/finish",
        Some(json!({"revision":c["revision"],"values":{(f):"first",(other):"second"}})),
    )
    .await;
    assert_eq!(r.error(), "invalid_value");
    assert!(s.recipients(id).await[0].signed_hash.is_none());
}

async fn unfinished_values_stay_private() {
    let (s, id, b, c) = setup(text()).await;
    let read = || async {
        let mut result = Vec::new();
        for path in ["recipients/1/tabs", "form_data"] {
            result.push(
                s.rest(Method::GET, &format!("/envelopes/{id}/{path}"), &json!({}))
                    .await,
            );
        }
        result
    };
    let before = read().await;
    assert_eq!(
        save(&s, &b, c["fields"][0]["id"].as_str().unwrap(), 1, "private")
            .await
            .status,
        204
    );
    assert_eq!(read().await, before);
}
