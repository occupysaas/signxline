//! What the envelope's trail says about its mails. The mail job is in the
//! signing crate, which can write these events and no others.

use std::collections::BTreeMap;

use signxline_core::mail::MailKind;
use signxline_store::{Account, EnvelopeRow, Tx};
use time::OffsetDateTime;

use crate::error::ApiError;
use crate::state::ApiState;
use crate::write::{Target, Writer, append_audit, audit_effect};

/// How a mail ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailEnd {
    /// The mail server has taken it.
    Sent,
    /// It is given up, and each attempt was refused.
    Failed,
    /// It is given up or no longer applies, and the result of an attempt isn't
    /// known: it may have arrived.
    Unconfirmed,
}

/// A mail of an envelope that ended.
#[derive(Clone, Copy, Debug)]
pub struct EndedMail<'a> {
    pub account: &'a Account,
    /// As it is now.
    pub envelope: &'a EnvelopeRow,
    pub kind: MailKind,
    /// The `recipientId` it was for; none for the sender.
    pub to: Option<u32>,
    pub end: MailEnd,
}

/// Records in `tx`, which holds the lock of the envelope's row, how a mail
/// ended.
pub async fn record_mail(
    tx: &mut (dyn Tx + '_),
    state: &ApiState,
    mail: &EndedMail<'_>,
    now: OffsetDateTime,
) -> Result<(), ApiError> {
    let action = match mail.end {
        MailEnd::Sent => "mail_sent",
        MailEnd::Failed => "mail_failed",
        MailEnd::Unconfirmed => "mail_unconfirmed",
    };
    let kind = match mail.kind {
        MailKind::Invitation => "invitation",
        MailKind::Declined => "declined",
        MailKind::Voided => "voided",
    };
    let mut details = BTreeMap::from([("mail".to_owned(), kind.to_owned())]);
    if let Some(to) = mail.to {
        details.insert("recipient_id".to_owned(), to.to_string());
    }
    let target = Target {
        state,
        writer: &Writer::system(mail.account.clone()),
        envelope_id: mail.envelope.id,
        now,
        client_ip: None,
    };
    let event = (audit_effect(action, details), mail.envelope.status);
    append_audit(tx, &target, vec![event]).await
}
