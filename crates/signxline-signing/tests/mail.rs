//! The mail job.

mod common;

use axum::http::{Method, StatusCode};
use common::{Signing, signer, signing, token_in};
use serde_json::json;
use signxline_api::jobs::JobFailure;
use signxline_core::EnvelopeId;
use signxline_core::audit::Actor;
use signxline_core::envelope::{EnvelopeStatus, RecipientStatus};
use signxline_mail::MailError;
use signxline_oauth::{Clock, random};
use signxline_signing::deliver::settle_failed;
use signxline_store::{Job, LinkUse, MailStatus};
use uuid::Uuid;

fn mail_id(job: &Job) -> Uuid {
    job.payload["mail"].as_str().unwrap().parse().unwrap()
}

async fn status(s: &Signing, job: &Job) -> MailStatus {
    let mut tx = s.env.store.begin().await.unwrap();
    let mail = tx.mail(mail_id(job)).await.unwrap().unwrap();
    tx.rollback().await.unwrap();
    mail.status
}

fn temporary() -> Result<(), MailError> {
    Err(MailError::Retry("busy".to_owned()))
}

/// The mail events of the trail, all by the system: action, mail, recipient.
async fn events(s: &Signing, envelope: EnvelopeId) -> Vec<(String, String, Option<String>)> {
    let trail = s.trail(envelope).await.into_iter();
    trail
        .filter(|r| r.action.starts_with("mail_"))
        .map(|r| {
            assert_eq!((&r.actor, &r.client_ip), (&Actor::System, &None));
            let recipient = r.details.get("recipient_id").cloned();
            (r.action, r.details["mail"].clone(), recipient)
        })
        .collect()
}

fn event(action: &str, mail: &str, recipient: Option<&str>) -> (String, String, Option<String>) {
    (
        action.to_owned(),
        mail.to_owned(),
        recipient.map(str::to_owned),
    )
}

#[tokio::test]
async fn token_is_made_at_the_send() {
    let s = signing().await;
    let envelope = s.sent(vec![signer(1, 1)]).await;
    let job = s.jobs().await.remove(0);
    // The job and the outbox hold no link.
    assert_eq!(job.payload, json!({"mail": mail_id(&job)}));
    // An answer that was lost: the mail may have arrived.
    s.mailer.answer(temporary());
    let failed = s.deliver(&job).await;
    assert_eq!(failed, Err(JobFailure::Retry("busy".to_owned())));
    assert_eq!(status(&s, &job).await, MailStatus::Queued);
    assert!(events(&s, envelope).await.is_empty());
    s.deliver(&job).await.unwrap();
    assert_eq!(status(&s, &job).await, MailStatus::Sent);

    let mails = s.mailer.take();
    assert_eq!(mails.len(), 2);
    assert_eq!(mails[0].message_id, mails[1].message_id);
    assert!(mails[0].message_id.starts_with(&mail_id(&job).to_string()));
    let tokens = [token_in(&mails[0]), token_in(&mails[1])];
    assert_ne!(tokens[0], tokens[1]);
    for token in &tokens {
        let opened = s.open("link", token).await;
        assert_eq!(opened.status, StatusCode::CREATED);
    }
    let mail = &mails[1];
    assert_eq!(mail.to, "signer1@example.test");
    assert_eq!((&*mail.to_name, &*mail.subject), ("Signer 1", "The lease"));
    assert!(mail.text.contains("Please read it."));
    assert_eq!(
        events(&s, envelope).await,
        [event("mail_sent", "invitation", Some("1"))]
    );

    // A second run of a job that is done sends nothing.
    s.deliver(&job).await.unwrap();
    assert!(s.mailer.take().is_empty());
}

/// The link's row is there, committed, when the mail goes out.
#[tokio::test]
async fn the_link_is_stored_first() {
    use async_trait::async_trait;
    use signxline_mail::{Mailer, Message};

    struct Opens<'a>(&'a Signing);
    #[async_trait]
    impl Mailer for Opens<'_> {
        fn message_id(&self, mail: Uuid) -> String {
            mail.to_string()
        }
        async fn send(&self, message: &Message) -> Result<(), MailError> {
            let hash = random::hash(&token_in(message));
            let now = self.0.env.clock.now();
            let mut tx = self.0.env.store.begin().await.unwrap();
            let used = tx
                .open_signing_link(hash, Uuid::new_v4(), [1; 32], now)
                .await;
            assert!(matches!(used.unwrap(), LinkUse::Opened(..)));
            // Valid for 120 days.
            let late = now + time::Duration::days(120);
            let used = tx.open_signing_link(hash, Uuid::new_v4(), [1; 32], late);
            assert_eq!(used.await.unwrap(), LinkUse::Unknown);
            let used = tx.open_signing_link(
                hash,
                Uuid::new_v4(),
                [1; 32],
                late - time::Duration::seconds(1),
            );
            assert!(matches!(used.await.unwrap(), LinkUse::Opened(..)));
            tx.rollback().await.unwrap();
            Ok(())
        }
    }
    let s = signing().await;
    s.sent(vec![signer(1, 1)]).await;
    let job = s.jobs().await.remove(0);
    let opens = Opens(&s);
    let sent = signxline_signing::deliver::run(&s.state, &opens, &job, s.env.clock.now());
    sent.await.unwrap();
}

#[tokio::test]
async fn mail_that_no_longer_applies_is_dropped() {
    let s = signing().await;
    // A void, a change of address, a turn that is over, a clientUserId.
    for how in ["void", "address", "waiting", "signed", "embedded"] {
        let envelope = s.sent(vec![signer(1, 1)]).await;
        let job = s.jobs().await.remove(0);
        match how {
            "void" => s.void(envelope).await,
            "address" => {
                let mut ann = signer(1, 1);
                ann["email"] = "new@example.test".into();
                s.change(envelope, ann).await;
            }
            "waiting" => {
                s.set_first(envelope, |r| r.status = RecipientStatus::Created)
                    .await;
            }
            "signed" => {
                s.set_first(envelope, |r| r.status = RecipientStatus::Completed)
                    .await;
            }
            _ => {
                s.set_first(envelope, |r| r.client_user_id = Some("c1".to_owned()))
                    .await;
            }
        }
        s.deliver(&job).await.unwrap();
        assert_eq!(status(&s, &job).await, MailStatus::Dropped, "{how}");
        assert!(s.mailer.take().is_empty(), "{how}");
        assert!(events(&s, envelope).await.is_empty(), "{how}");
        // Whoever has a new address is invited there, once.
        let further: Vec<_> = s.mails().await.into_iter().map(|m| m.to).collect();
        let wanted: &[&str] = match how {
            "address" => &["new@example.test"],
            _ => &[],
        };
        assert_eq!(further, wanted, "{how}");
    }

    // The envelope is gone, and its mails with it.
    let lost = Job {
        payload: json!({"mail": Uuid::new_v4()}),
        ..s_job(&s).await
    };
    s.deliver(&lost).await.unwrap();
    for payload in [json!({}), json!({"mail": "x"}), json!({"mail": 1})] {
        let bad = Job {
            payload,
            ..lost.clone()
        };
        let failed = s.deliver(&bad).await;
        assert!(matches!(failed, Err(JobFailure::Permanent(_))));
    }
    assert!(s.mailer.take().is_empty());
}

async fn s_job(s: &Signing) -> Job {
    s.sent(vec![signer(1, 1)]).await;
    s.jobs().await.remove(0)
}

/// Why it was voided or declined is for the sender only.
#[tokio::test]
async fn reasons_go_to_the_sender_only() {
    let s = signing().await;
    let envelope = s.sent(vec![signer(1, 1), signer(2, 1)]).await;
    s.mails().await;
    s.void(envelope).await;
    let mails = s.mails().await;
    assert_eq!(mails.len(), 2);
    for mail in &mails {
        assert!(!format!("{}{}{}", mail.text, mail.html, mail.subject).contains("Never mind"));
        assert!(!mail.text.contains("/s/"));
    }
    let told = events(&s, envelope).await;
    assert_eq!(told.len(), 4);
    assert_eq!(told[2].1, "voided");

    // A decline, as Plan 1.5's own route will write it.
    let envelope = s.sent(vec![signer(1, 1), signer(2, 1)]).await;
    s.mails().await;
    decline(&s, envelope, "Too expensive").await;
    let mails = s.mails().await;
    let mut to: Vec<_> = mails.iter().map(|m| m.to.as_str()).collect();
    to.sort_unstable();
    assert_eq!(to, ["admin-a@example.test", "signer2@example.test"]);
    for mail in &mails {
        let all = format!("{}{}", mail.text, mail.html);
        let sender = mail.to.starts_with("admin");
        assert_eq!(all.contains("Too expensive"), sender, "{}", mail.to);
        assert!(all.contains("Signer 1"), "{}", mail.to);
    }
    let told = events(&s, envelope).await;
    assert!(told.contains(&event("mail_sent", "declined", None)));
    assert!(told.contains(&event("mail_sent", "declined", Some("2"))));
}

/// Recipient 1 declines, through the writer for signers.
async fn decline(s: &Signing, envelope: EnvelopeId, reason: &str) {
    use signxline_api::entry::{Door, Opening, open};
    use signxline_api::write::{
        Change, Retry, SessionChange, SigningChange, Target, write_envelope,
    };
    use signxline_core::envelope::{Action, apply};

    let token = s.view(envelope, &[]).await;
    let Ok(Opening::Opened(opened)) = open(&s.env.api, Door::View, &token, None).await else {
        panic!("it opens");
    };
    let target = Target::new(&s.env.api, &opened.writer, envelope, None);
    let action = Action::Declined { recipient_id: 1 };
    let done = write_envelope(&target, Retry::Fresh, |fresh| {
        let next = apply(&fresh.state(), &action, target.now).expect("they may decline");
        let mut change = Change::new(next, ());
        let mut recipient = fresh.recipients[0].clone();
        recipient.decline_reason = Some(reason.to_owned());
        change.signing = Some(SigningChange {
            recipient,
            values: None,
            session: SessionChange::End,
        });
        Ok(change)
    });
    done.await.unwrap();
}

#[tokio::test]
async fn the_recipients_own_words_come_first() {
    let s = signing().await;
    let mut ann = signer(1, 1);
    ann["emailNotification"] = json!({"emailSubject": "Yours", "emailBody": "Dear Ann"});
    s.sent(vec![ann, signer(2, 1)]).await;
    let mut mails = s.mails().await;
    mails.sort_by(|a, b| a.to.cmp(&b.to));
    assert_eq!(mails[0].subject, "Yours");
    assert!(mails[0].text.contains("Dear Ann") && !mails[0].text.contains("Please read"));
    assert_eq!(mails[1].subject, "The lease");
}

#[tokio::test]
async fn giving_up_is_recorded() {
    let s = signing().await;
    let gone = || Err(MailError::Permanent("refused".to_owned()));
    let envelope = s.sent(vec![signer(1, 1)]).await;
    let job = s.jobs().await.remove(0);
    assert_eq!((job.attempts, job.max_attempts), (1, 12));
    s.mailer.answer(gone());
    let failed = s.deliver(&job).await;
    assert_eq!(failed, Err(JobFailure::Permanent("refused".to_owned())));
    assert_eq!(status(&s, &job).await, MailStatus::Failed);
    let failure = [event("mail_failed", "invitation", Some("1"))];
    assert_eq!(events(&s, envelope).await, failure);

    let envelope = s.sent(vec![signer(1, 1)]).await;
    let mut job = s.jobs().await.remove(0);
    for attempt in 1..=12 {
        assert_eq!(status(&s, &job).await, MailStatus::Queued);
        assert!(events(&s, envelope).await.is_empty());
        job.attempts = attempt;
        s.mailer.answer(temporary());
        let failed = s.deliver(&job).await;
        assert!(matches!(failed, Err(JobFailure::Retry(_))));
    }
    assert_eq!(status(&s, &job).await, MailStatus::Failed);
    assert_eq!(events(&s, envelope).await, failure);
}

#[tokio::test]
async fn a_worker_dies_on_the_last_try() {
    let s = signing().await;
    let envelope = s.sent(vec![signer(1, 1)]).await;
    let job = s.jobs().await.remove(0);
    let now = s.env.clock.now();
    assert_eq!(settle_failed(&s.state, now).await, Ok(0));
    let lease = job.lease.clone().unwrap();
    let store = &s.env.store;
    store.fail_job(job.id, &lease, "died", true).await.unwrap();
    assert_eq!(settle_failed(&s.state, now).await, Ok(1));
    assert_eq!(settle_failed(&s.state, now).await, Ok(0));
    assert_eq!(status(&s, &job).await, MailStatus::Failed);
    assert_eq!(
        events(&s, envelope).await,
        [event("mail_failed", "invitation", Some("1"))]
    );
}

/// A worker that is stopped while it sends, before or after the server has
/// taken the mail, leaves it queued; whoever has the job next sends it.
#[tokio::test]
async fn a_stopped_worker_loses_no_mail() {
    use async_trait::async_trait;
    use signxline_mail::{Mailer, Message};
    use std::sync::Mutex;
    use tokio::sync::Notify;

    struct Hangs {
        takes: bool,
        taken: Mutex<Vec<Message>>,
        reached: Notify,
    }
    #[async_trait]
    impl Mailer for Hangs {
        fn message_id(&self, mail: Uuid) -> String {
            format!("{mail}@example.test")
        }
        async fn send(&self, message: &Message) -> Result<(), MailError> {
            if self.takes {
                self.taken.lock().unwrap().push(message.clone());
            }
            self.reached.notify_one();
            std::future::pending().await
        }
    }
    let s = signing().await;
    for takes in [false, true] {
        let envelope = s.sent(vec![signer(1, 1)]).await;
        let job = s.jobs().await.remove(0);
        let hangs = Hangs {
            takes,
            taken: Mutex::default(),
            reached: Notify::new(),
        };
        {
            let run = signxline_signing::deliver::run(&s.state, &hangs, &job, s.env.clock.now());
            tokio::pin!(run);
            tokio::select! {
                _ = &mut run => panic!("it hangs"),
                () = hangs.reached.notified() => {}
            }
        }
        assert_eq!(status(&s, &job).await, MailStatus::Queued);
        assert!(events(&s, envelope).await.is_empty());
        let next = Job {
            attempts: 2,
            ..job.clone()
        };
        s.deliver(&next).await.unwrap();
        let sent = s.mailer.take();
        assert_eq!(sent.len(), 1);
        let id = format!("{}@example.test", mail_id(&job));
        assert_eq!(sent[0].message_id, id);
        let taken = hangs.taken.lock().unwrap().clone();
        for first in &taken {
            assert_eq!(first.message_id, id);
            assert_eq!(
                s.open("link", &token_in(first)).await.status,
                StatusCode::CREATED
            );
        }
        assert_eq!(status(&s, &job).await, MailStatus::Sent);
        assert_eq!(events(&s, envelope).await.len(), 1);
    }
}

#[tokio::test]
async fn a_resend_makes_another_link() {
    let s = signing().await;
    let envelope = s.sent(vec![signer(1, 1)]).await;
    let first = s.invitation().await;
    let path = format!("/envelopes/{envelope}?resend_envelope=true");
    s.rest(Method::PUT, &path, &json!({})).await;
    let second = s.invitation().await;
    assert_ne!(first, second);
    for token in [first, second] {
        assert_eq!(s.open("link", &token).await.status, StatusCode::CREATED);
    }
    let viewer = s.env.admin_viewer();
    let mut tx = s.env.store.begin().await.unwrap();
    let row = tx.get_envelope(s.env.a.id, envelope, &viewer).await;
    assert_eq!(row.unwrap().unwrap().status, EnvelopeStatus::Sent);
}
