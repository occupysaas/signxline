//! What the clean-up job does for the signing. The signing itself is tested in
//! `signxline-signing`, and that `serve` sends the mails in `logs_signing.rs`.

mod common;

use std::time::Duration;

use axum::http::Method;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use common::rest::rest;
use serde_json::json;
use signxline::worker::{CleanupHandler, JobHandler};
use signxline_core::UserId;
use signxline_store::{DELIVER_MAIL_KIND, LinkUse, MailStatus, SigningLinkRow, Viewer};
use time::OffsetDateTime;
use uuid::Uuid;

/// Links that have expired go, and a mail whose worker died is given up.
#[tokio::test]
async fn the_clean_up_covers_signing() {
    let e = rest(|_| {}).await;
    let envelope = json!({
        "status": "sent",
        "emailSubject": "Lease",
        "documents": [{
            "documentId": "1",
            "name": "a.pdf",
            "documentBase64": STANDARD.encode("%PDF-1.7 x"),
        }],
        "recipients": {"signers": [{
            "recipientId": "1", "name": "Ben", "email": "ben@example.test",
        }]},
    });
    let made = e.call(Method::POST, "/envelopes", envelope).await;
    let envelope = made["envelopeId"].as_str().unwrap().parse().unwrap();
    let store = &e.app.store;

    let claimed = store.claim_jobs("w", &[DELIVER_MAIL_KIND], 1, Duration::from_secs(60));
    let job = claimed.await.unwrap().remove(0);
    let lease = job.lease.clone().unwrap();
    store.fail_job(job.id, &lease, "died", true).await.unwrap();

    let now = OffsetDateTime::now_utc();
    let anyone = Viewer {
        user: UserId::new(),
        admin: true,
    };
    let mut tx = store.begin().await.unwrap();
    let rows = tx.recipients(e.account, &anyone, envelope).await.unwrap();
    for (hash, left) in [([1; 32], -1), ([2; 32], 1)] {
        let link = SigningLinkRow {
            token_hash: hash,
            guid: rows[0].recipient_id_guid,
            link_version: rows[0].link_version,
            created_at: now - time::Duration::days(120),
            expires_at: now + time::Duration::hours(left),
        };
        tx.insert_signing_link(&link).await.unwrap();
    }
    tx.commit().await.unwrap();

    CleanupHandler.run(&e.app, &job).await.unwrap();

    let mut tx = store.begin().await.unwrap();
    let id: Uuid = job.payload["mail"].as_str().unwrap().parse().unwrap();
    let mail = tx.mail(id).await.unwrap().unwrap();
    assert_eq!(mail.status, MailStatus::Failed);
    // As of a time at which both held: the one that is unknown is deleted.
    let then = now - time::Duration::days(1);
    for (hash, kept) in [([1; 32], false), ([2; 32], true)] {
        let used = tx.open_signing_link(hash, Uuid::new_v4(), [9; 32], then);
        let found = !matches!(used.await.unwrap(), LinkUse::Unknown);
        assert_eq!(found, kept);
    }
}
