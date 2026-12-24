//! Which mails a change of an envelope causes (Plan 1.5 spec §7.4, D-0153).

use crate::envelope::{EnvelopeState, EnvelopeStatus, RecipientState, RecipientStatus};
use crate::ids::RecipientIdGuid;

/// What a mail says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MailKind {
    Invitation,
    Declined,
    Voided,
}

/// Whom a mail goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MailTo {
    /// By `recipientId`, as it is after the change.
    Recipient(u32),
    Sender,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mail {
    pub kind: MailKind,
    pub to: MailTo,
}

/// What the mails depend on that the state machine doesn't know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailRecipient {
    pub recipient_id: u32,
    pub guid: RecipientIdGuid,
    pub email: String,
    /// Has a `clientUserId`: signs in the sender's app and gets no mail.
    pub embedded: bool,
}

/// An envelope before or after a change.
#[derive(Clone, Copy, Debug)]
pub struct MailSide<'a> {
    pub state: &'a EnvelopeState,
    pub recipients: &'a [MailRecipient],
}

impl<'a> MailSide<'a> {
    /// The recipients who get mail at all, by routing order, then ID.
    fn mailed(self) -> Vec<(&'a MailRecipient, &'a RecipientState)> {
        let mut out: Vec<_> = self
            .recipients
            .iter()
            .filter(|row| !row.embedded)
            .filter_map(|row| {
                let mut states = self.state.recipients.iter();
                let state = states.find(|r| r.recipient_id == row.recipient_id)?;
                state.kind.can_act().then_some((row, state))
            })
            .collect();
        out.sort_by_key(|(_, state)| (state.routing_order, state.recipient_id));
        out
    }

    /// The same person's row, if their turn had come here and they were told
    /// by mail. The GUID says who it is: a `recipientId` can be used again.
    fn invited(self, guid: RecipientIdGuid) -> Option<&'a MailRecipient> {
        let mailed = self.mailed().into_iter();
        mailed
            .filter(|(_, state)| state.status != RecipientStatus::Created)
            .map(|(row, _)| row)
            .find(|row| row.guid == guid)
    }
}

/// The net of one committed change, whatever number of actions it took.
/// `before` is `None` for a create. `resend` is the one thing a state can't
/// show.
///
/// The end of the signing, `Finalize`, causes none here: the completion mails
/// are Plan 1.6's.
pub fn mails(before: Option<MailSide<'_>>, after: MailSide<'_>, resend: bool) -> Vec<Mail> {
    let status = after.state.status;
    let changed = before.is_none_or(|before| before.state.status != status);
    let invited = |row: &MailRecipient| before.and_then(|before| before.invited(row.guid));
    let to_recipient = |kind, id| Mail {
        kind,
        to: MailTo::Recipient(id),
    };
    match status {
        EnvelopeStatus::Sent | EnvelopeStatus::Delivered => after
            .mailed()
            .into_iter()
            .filter(|(_, state)| {
                matches!(
                    state.status,
                    RecipientStatus::Sent | RecipientStatus::Delivered
                )
            })
            .filter(|(row, _)| resend || invited(row).is_none_or(|old| old.email != row.email))
            .map(|(row, _)| to_recipient(MailKind::Invitation, row.recipient_id))
            .collect(),
        EnvelopeStatus::Declined if changed => {
            let sender = Mail {
                kind: MailKind::Declined,
                to: MailTo::Sender,
            };
            let others = after
                .mailed()
                .into_iter()
                .filter(|(row, state)| {
                    state.status != RecipientStatus::Declined && invited(row).is_some()
                })
                .map(|(row, _)| to_recipient(MailKind::Declined, row.recipient_id));
            std::iter::once(sender).chain(others).collect()
        }
        EnvelopeStatus::Voided if changed => after
            .mailed()
            .into_iter()
            .filter(|(row, _)| invited(row).is_some())
            .map(|(row, _)| to_recipient(MailKind::Voided, row.recipient_id))
            .collect(),
        _ => Vec::new(),
    }
}
