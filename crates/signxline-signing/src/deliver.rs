//! The mail job (Plan 1.5 spec §7.4). An outbox row says whom a mail is for and
//! of which kind; what it says is made here, from the data as it is now.
//!
//! **The token** of an invitation is made at each attempt. Its hash is
//! committed before the mail goes out, so that a link that arrives always
//! opens. An attempt that fails leaves its link valid too: the mail may have
//! arrived all the same.
//!
//! **At least once.** A worker that stops after the server took the mail, and
//! before that is recorded, sends it again, with the same `Message-ID`.
//!
//! **No false claim.** Before a mail is handed over, its row says so. If all
//! attempts are over and the result of one was never recorded, the trail says
//! `mail_unconfirmed`, not that it failed.
//!
//! No address, name, text or link is in an error or a log line.

use std::collections::HashSet;

use serde_json::Value;
use signxline_api::ApiError;
use signxline_api::envelopes::now_millis;
use signxline_api::jobs::JobFailure;
use signxline_api::mails::{EndedMail, MailEnd, record_mail};
use signxline_core::envelope::{EnvelopeStatus, RecipientStatus};
use signxline_core::mail::MailKind;
use signxline_core::{RecipientIdGuid, UserId};
use signxline_mail::{MailError, Mailer, Vars, render};
use signxline_oauth::random;
use signxline_store::{
    Account, EnvelopeRow, Job, MailRow, MailStatus, MailTarget, RecipientRow, SigningLinkRow,
    StoreError, Tx, Viewer,
};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::session::own_or;
use crate::state::SigningState;

/// Sends the mail of `job`. One that is gone or has ended is done; one that no
/// longer applies is dropped. After the last attempt the mail is given up, once,
/// which its envelope's trail says.
pub async fn run(
    state: &SigningState,
    mailer: &dyn Mailer,
    job: &Job,
    now: OffsetDateTime,
) -> Result<(), JobFailure> {
    let id = job.payload.get("mail").and_then(Value::as_str);
    let Some(id) = id.and_then(|id| Uuid::parse_str(id).ok()) else {
        let error = "the mail job's payload is not valid";
        return Err(JobFailure::Permanent(error.to_owned()));
    };
    let failure = match send(state, mailer, id, now).await {
        Ok(()) => return Ok(()),
        Err(Failure::NotSent(failure)) => failure,
        // It hasn't failed. After the last attempt `settle_failed` ends it.
        Err(Failure::NotRecorded(e)) => {
            tracing::warn!(mail = %id, error = %e, "a mail that was sent could not be recorded");
            return Err(retry(e));
        }
    };
    let last = job.attempts >= job.max_attempts;
    if (last || matches!(failure, JobFailure::Permanent(_)))
        && let Err(e) = give_up(state, id, now_millis(&*state.api.oauth.clock)).await
    {
        // `settle_failed` finds it.
        tracing::warn!(mail = %id, error = %e, "a mail that failed could not be recorded");
    }
    Err(failure)
}

/// Why a mail isn't recorded as sent.
enum Failure {
    /// The mail server hasn't taken it, as far as one can tell.
    NotSent(JobFailure),
    /// It has.
    NotRecorded(StoreError),
}

impl From<JobFailure> for Failure {
    fn from(e: JobFailure) -> Failure {
        Failure::NotSent(e)
    }
}

/// Gives up the mails whose job has failed without saying so: its worker died
/// at the last attempt, or the result could not be recorded. Returns how many.
/// One that can't be ended is left for the next call.
pub async fn settle_failed(state: &SigningState, now: OffsetDateTime) -> Result<u64, JobFailure> {
    let mut tx = state.api.store.begin().await.map_err(retry)?;
    let mails = tx.mails_of_failed_jobs().await.map_err(retry)?;
    tx.rollback().await.map_err(retry)?;
    let mut settled = 0;
    for mail in mails {
        let how = |held: &Held| match held.attempted {
            true => MailEnd::Unconfirmed,
            false => MailEnd::Failed,
        };
        match end(state, mail.id, how, now).await {
            Ok(ended) => settled += u64::from(ended),
            Err(e) => tracing::warn!(mail = %mail.id, error = %e, "a mail stays unsettled"),
        }
    }
    Ok(settled)
}

/// An envelope as its mails need it, whose row the transaction holds.
struct Held {
    mail: MailRow,
    account: Account,
    envelope: EnvelopeRow,
    recipients: Vec<RecipientRow>,
    /// The mail is to the sender, or to an address that is still the
    /// recipient's.
    same_address: bool,
    /// It was handed over before, or may have been.
    attempted: bool,
    /// Whoever may have got an invitation at the address they have now.
    invited: HashSet<RecipientIdGuid>,
}

/// Locks the mail's envelope and reads both. None if the mail is gone or has
/// ended.
async fn hold(tx: &mut (dyn Tx + '_), id: Uuid) -> Result<Option<Held>, StoreError> {
    let Some(place) = tx.mail_place(id).await? else {
        return Ok(None);
    };
    let Some(account) = tx.get_account(place.account).await? else {
        return Ok(None);
    };
    // The server itself sees every envelope.
    let viewer = Viewer {
        user: UserId::new(),
        admin: true,
    };
    if !tx
        .lock_envelope(account.id, &viewer, place.envelope)
        .await?
    {
        return Ok(None);
    }
    // Read again: the lock may have waited for a change.
    let Some(place) = tx.mail_place(id).await? else {
        return Ok(None);
    };
    let Some(envelope) = tx.get_envelope(account.id, place.envelope, &viewer).await? else {
        return Ok(None);
    };
    if place.mail.status != MailStatus::Queued {
        return Ok(None);
    }
    Ok(Some(Held {
        recipients: tx.recipients(account.id, &viewer, place.envelope).await?,
        mail: place.mail,
        same_address: place.same_address,
        invited: tx.invited_recipients(account.id, place.envelope).await?,
        attempted: place.attempted,
        account,
        envelope,
    }))
}

impl Held {
    fn recipient(&self, guid: RecipientIdGuid) -> Option<&RecipientRow> {
        self.recipients.iter().find(|r| r.recipient_id_guid == guid)
    }

    /// Whether the mail still says something true, to someone it is for.
    fn applies(&self) -> bool {
        use EnvelopeStatus::{Declined, Delivered, Sent, Voided};
        let to = match self.mail.to {
            MailTarget::Sender(_) => None,
            MailTarget::Recipient(guid) => match self.recipient(guid) {
                // Someone who signs in the sender's app gets no mail.
                Some(to) if to.client_user_id.is_none() => Some(to),
                _ => return false,
            },
        };
        let status = self.envelope.status;
        let told = to.is_none_or(|to| self.invited.contains(&to.recipient_id_guid));
        match self.mail.kind {
            // At a new address another one is queued.
            MailKind::Invitation => {
                matches!(status, Sent | Delivered)
                    && self.same_address
                    && to.is_some_and(|to| {
                        matches!(
                            to.status,
                            RecipientStatus::Sent | RecipientStatus::Delivered
                        )
                    })
            }
            // To someone who was never told of the envelope this says nothing.
            MailKind::Declined => status == Declined && told,
            MailKind::Voided => status == Voided && told,
        }
    }

    /// Ends the mail and records how. False if it had ended.
    async fn finish(
        &self,
        tx: &mut (dyn Tx + '_),
        state: &SigningState,
        end: MailEnd,
        now: OffsetDateTime,
    ) -> Result<bool, StoreError> {
        let status = match end {
            MailEnd::Sent => MailStatus::Sent,
            MailEnd::Failed | MailEnd::Unconfirmed => MailStatus::Failed,
        };
        if !tx.finish_mail(self.mail.id, status).await? {
            return Ok(false);
        }
        let to = match self.mail.to {
            MailTarget::Recipient(guid) => self.recipient(guid).map(|to| to.recipient_id),
            MailTarget::Sender(_) => None,
        };
        let ended = EndedMail {
            account: &self.account,
            envelope: &self.envelope,
            kind: self.mail.kind,
            to,
            end,
        };
        record_mail(tx, &state.api, &ended, now)
            .await
            .map_err(|_: ApiError| StoreError::Db("the audit event was not written".into()))?;
        Ok(true)
    }
}

async fn send(
    state: &SigningState,
    mailer: &dyn Mailer,
    id: Uuid,
    now: OffsetDateTime,
) -> Result<(), Failure> {
    let mut tx = state.api.store.begin().await.map_err(retry)?;
    let Some(held) = hold(&mut *tx, id).await.map_err(retry)? else {
        return Ok(());
    };
    if !held.applies() {
        let dropped = tx.finish_mail(id, MailStatus::Dropped).await;
        dropped.map_err(retry)?;
        return Ok(tx.commit().await.map_err(retry)?);
    }
    let sender = tx.get_user(held.envelope.sender_user_id).await;
    let sender = sender
        .map_err(retry)?
        .ok_or_else(|| JobFailure::Permanent("the envelope has no sender".to_owned()))?;
    let (to, link) = match held.mail.to {
        MailTarget::Sender(_) => (None, None),
        MailTarget::Recipient(guid) => {
            let to = held.recipient(guid);
            let link = match (held.mail.kind, to) {
                (MailKind::Invitation, Some(to)) => Some(link(&mut *tx, state, to, now).await?),
                _ => None,
            };
            (to, link)
        }
    };
    // Before the mail goes out: a link that arrives must open, and whoever
    // finds the mail unsettled must know that it may have arrived.
    tx.begin_mail(id).await.map_err(retry)?;
    tx.commit().await.map_err(retry)?;

    let decliner = held
        .recipients
        .iter()
        .find(|r| r.status == RecipientStatus::Declined);
    let about = match held.mail.kind {
        MailKind::Declined => decliner,
        MailKind::Invitation | MailKind::Voided => to,
    };
    let subject = to.map_or_else(
        || held.envelope.email_subject.clone(),
        |to| own_or(&to.email_subject, &held.envelope.email_subject),
    );
    let body = to.map_or_else(String::new, |to| {
        own_or(&to.email_body, &held.envelope.email_blurb)
    });
    let vars = Vars {
        account: &held.account.name,
        sender: &sender.name,
        recipient: about.map_or("", |r| &r.name),
        subject: &subject,
        body: &body,
        link: link.as_deref(),
        // For the sender only.
        reason: match to {
            None => decliner.and_then(|r| r.decline_reason.as_deref()),
            Some(_) => None,
        },
    };
    let address = to.map_or((&*sender.email, &*sender.name), |to| {
        (&*to.email, &*to.name)
    });
    let mail = render(held.mail.kind, address, &vars, mailer.message_id(id));
    mailer.send(&mail).await.map_err(|e| match e {
        MailError::Retry(e) => JobFailure::Retry(e),
        MailError::Permanent(e) => JobFailure::Permanent(e),
    })?;

    // Sending may have taken minutes.
    let now = now_millis(&*state.api.oauth.clock);
    end(state, id, |_| MailEnd::Sent, now)
        .await
        .map_err(Failure::NotRecorded)?;
    Ok(())
}

/// Makes a link of the recipient `to` and stores its hash.
async fn link(
    tx: &mut (dyn Tx + '_),
    state: &SigningState,
    to: &RecipientRow,
    now: OffsetDateTime,
) -> Result<String, JobFailure> {
    let token = random::token();
    let row = SigningLinkRow {
        token_hash: random::hash(token.expose()),
        guid: to.recipient_id_guid,
        link_version: to.link_version,
        created_at: now,
        expires_at: now + Duration::days(state.config.link_days.into()),
    };
    tx.insert_signing_link(&row).await.map_err(retry)?;
    Ok(state.config.link(token.expose()))
}

/// Gives the mail up after its last attempt failed.
async fn give_up(state: &SigningState, id: Uuid, now: OffsetDateTime) -> Result<bool, StoreError> {
    end(state, id, |_| MailEnd::Failed, now).await
}

/// Ends the mail if it is still queued, as `how` says.
async fn end(
    state: &SigningState,
    id: Uuid,
    how: impl FnOnce(&Held) -> MailEnd + Send,
    now: OffsetDateTime,
) -> Result<bool, StoreError> {
    let mut tx = state.api.store.begin().await?;
    let Some(held) = hold(&mut *tx, id).await? else {
        return Ok(false);
    };
    let end = how(&held);
    let ended = held.finish(&mut *tx, state, end, now).await?;
    tx.commit().await?;
    if ended && end != MailEnd::Sent {
        tracing::warn!(mail = %id, result = ?end, "a mail is given up");
    }
    Ok(ended)
}

fn retry(e: StoreError) -> JobFailure {
    JobFailure::Retry(format!("store: {e}"))
}
