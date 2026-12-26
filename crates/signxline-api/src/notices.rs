//! One wakeup per active email recipient. All changes hold the envelope lock.
use crate::{
    ApiError,
    envelopes::store_error,
    timers::replace_due,
    write::{Target, enqueue_mail, millis},
};
use signxline_core::{
    envelope::{EnvelopeState, RecipientStatus},
    mail::MailKind,
};
use signxline_store::{
    DueKey, DueRow, MailRow, MailStatus, MailTarget, NoticeCursor, NoticeStamp, RecipientRow,
    StoreError, Tx, WorkflowRow,
};
use uuid::Uuid;

const DAY: i64 = 86_400_000;

#[derive(serde::Deserialize)]
struct Policy {
    // Generation when these settings were installed. Resends don't change it.
    generation: i64,
    delay: Option<u16>,
    #[serde(default)]
    frequency: u16,
    #[serde(default)]
    warning: u16,
    #[serde(skip)]
    expiry: Option<i64>,
}

impl Policy {
    fn read(w: &WorkflowRow) -> Result<Self, StoreError> {
        let invalid = || StoreError::Db("invalid notice policy".into());
        let mut p: Self = serde_json::from_value(w.notification.clone().ok_or_else(invalid)?)
            .map_err(|_| invalid())?;
        if p.generation <= 0
            || p.generation as u64 > w.generation
            || p.delay.is_some_and(|d| d > 3650)
            || p.frequency > 3650
            || p.warning > 3650
        {
            return Err(invalid());
        }
        p.expiry = w.expires_at;
        Ok(p)
    }
    fn warning_at(&self) -> Option<i64> {
        if self.warning == 0 {
            return None;
        }
        Some(self.expiry?.saturating_sub(i64::from(self.warning) * DAY))
    }
    fn reminder_at(&self, c: &NoticeCursor) -> Option<i64> {
        if self.frequency == 0 && c.next_index > 0 {
            return None;
        }
        let days = i64::from(self.delay?)
            .checked_add(c.next_index.checked_mul(i64::from(self.frequency))?)?;
        c.activated_at.checked_add(days.checked_mul(DAY)?)
    }
    // Jump straight to the first future occurrence, even after a long outage.
    fn skip_through(&self, c: &mut NoticeCursor, now: i64) {
        if let Some(at) = self.reminder_at(c)
            && at <= now
        {
            let interval = i64::from(self.frequency) * DAY;
            let missed = now.saturating_sub(at).checked_div(interval).unwrap_or(0);
            c.next_index = c.next_index.saturating_add(1 + missed);
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum NoticeKind {
    Reminder,
    Warning,
}
impl NoticeKind {
    fn name(self) -> &'static str {
        match self {
            Self::Reminder => "reminder",
            Self::Warning => "warning",
        }
    }
    fn key(self, w: &WorkflowRow, r: &RecipientRow) -> DueKey {
        DueKey {
            account: w.account_id,
            envelope: w.envelope_id,
            kind: self.name().into(),
            subject: r.recipient_id_guid.to_string(),
        }
    }
}

fn next_notice(c: &NoticeCursor, p: &Policy, now: i64) -> Option<(NoticeKind, i64, i64)> {
    let reminder = p
        .reminder_at(c)
        .filter(|at| p.expiry.is_none_or(|e| *at < e));
    if c.warned_at.is_none()
        && let Some(at) = p.warning_at()
        && reminder.is_none_or(|r| at <= r.max(now))
    {
        return Some((NoticeKind::Warning, at, 0));
    }
    reminder.map(|at| (NoticeKind::Reminder, at, c.next_index))
}

fn active(r: &RecipientRow) -> bool {
    r.client_user_id.is_none()
        && r.kind.can_act()
        && matches!(r.status, RecipientStatus::Sent | RecipientStatus::Delivered)
}

pub(crate) async fn cancel(
    tx: &mut dyn Tx,
    t: &Target<'_>,
    r: &RecipientRow,
) -> Result<(), ApiError> {
    for kind in ["reminder", "warning"] {
        let key = DueKey {
            account: t.account().id,
            envelope: t.envelope_id,
            kind: kind.into(),
            subject: r.recipient_id_guid.to_string(),
        };
        replace_due(tx, &key, None).await.map_err(store_error)?;
    }
    tx.save_notice(t.account().id, t.envelope_id, r.recipient_id_guid, None)
        .await
        .map_err(store_error)
}

pub(crate) async fn sync(
    tx: &mut dyn Tx,
    t: &Target<'_>,
    w: &WorkflowRow,
    rows: &[RecipientRow],
    state: &EnvelopeState,
) -> Result<(), ApiError> {
    let p = Policy::read(w).map_err(store_error)?;
    let now = millis(t.now);
    for r in rows {
        let old = tx
            .notice_cursor(w.account_id, w.envelope_id, r.recipient_id_guid)
            .await
            .map_err(store_error)?;
        if !state.status.is_open()
            || w.failure_code.is_some()
            || !active(r)
            || state.route_plan.skipped.contains(&r.recipient_id)
        {
            if old.is_some() {
                cancel(tx, t, r).await?;
            }
            continue;
        }
        let version = i64::from(r.link_version);
        if old
            .as_ref()
            .is_some_and(|c| c.address_version == version && c.generation >= p.generation)
        {
            continue;
        }
        // Keep the anchor even while reminders are disabled.
        let mut anchor = now;
        if let Some(c) = old {
            if c.address_version == version {
                anchor = c.activated_at;
            }
            cancel(tx, t, r).await?;
        }
        let mut c = NoticeCursor {
            activated_at: anchor,
            next_index: i64::from(p.delay == Some(0)),
            warned_at: None,
            address_version: version,
            generation: w.generation.try_into().map_err(|_| ApiError::Internal)?,
        };
        p.skip_through(&mut c, now);
        schedule(tx, w, r, c, &p, now).await?;
    }
    Ok(())
}

pub(crate) async fn advance_notice(
    tx: &mut dyn Tx,
    t: &Target<'_>,
    w: &WorkflowRow,
    row: &DueRow,
) -> Result<(), ApiError> {
    let rows = tx
        .recipients(w.account_id, &t.viewer(), w.envelope_id)
        .await
        .map_err(store_error)?;
    let Some(r) = rows
        .iter()
        .find(|r| r.recipient_id_guid.to_string() == row.key.subject && active(r))
    else {
        return Ok(());
    };
    let Some(c) = tx
        .notice_cursor(w.account_id, w.envelope_id, r.recipient_id_guid)
        .await
        .map_err(store_error)?
    else {
        return Ok(());
    };
    let p = Policy::read(w).map_err(store_error)?;
    if c.generation < p.generation || c.address_version != i64::from(r.link_version) {
        return Ok(());
    }
    schedule(tx, w, r, c, &p, millis(t.now)).await
}

async fn schedule(
    tx: &mut dyn Tx,
    w: &WorkflowRow,
    r: &RecipientRow,
    mut c: NoticeCursor,
    p: &Policy,
    now: i64,
) -> Result<(), ApiError> {
    if let Some((kind, at, index)) = next_notice(&c, p, now)
        && at <= now
        && p.expiry.is_none_or(|e| now < e)
    {
        // The warning takes the place of all overdue reminders.
        let mut stamp = NoticeStamp {
            generation: c.generation,
            occurrence: index,
            address_version: c.address_version,
        };
        if kind == NoticeKind::Warning {
            c.warned_at = Some(now);
        }
        p.skip_through(&mut c, now);
        if kind == NoticeKind::Reminder {
            stamp.occurrence = c.next_index - 1;
        }
        queue_notice(tx, r, kind, stamp).await?;
    }
    tx.save_notice(w.account_id, w.envelope_id, r.recipient_id_guid, Some(&c))
        .await
        .map_err(store_error)?;
    if let Some((kind, at, index)) = next_notice(&c, p, now) {
        replace_due(tx, &kind.key(w, r), Some((at, index)))
            .await
            .map_err(store_error)?;
    }
    Ok(())
}

async fn queue_notice(
    tx: &mut dyn Tx,
    r: &RecipientRow,
    kind: NoticeKind,
    notice: NoticeStamp,
) -> Result<(), ApiError> {
    let kind = match kind {
        NoticeKind::Reminder => MailKind::Reminder,
        NoticeKind::Warning => MailKind::Warning,
    };
    enqueue_mail(
        tx,
        &MailRow {
            id: Uuid::new_v4(),
            to: MailTarget::Recipient(r.recipient_id_guid),
            kind,
            notice: Some(notice),
            status: MailStatus::Queued,
        },
    )
    .await
}

/// Recheck the recipient and settings immediately before making a signing link.
pub async fn notice_applies(
    tx: &mut dyn Tx,
    w: &WorkflowRow,
    r: &RecipientRow,
    mail: &MailRow,
    now: time::OffsetDateTime,
) -> Result<bool, StoreError> {
    let Some(n) = mail.notice else {
        return Ok(false);
    };
    if r.envelope_id != w.envelope_id
        || mail.to != MailTarget::Recipient(r.recipient_id_guid)
        || !active(r)
        || w.failure_code.is_some()
        || w.notification.is_none()
        || n.address_version != i64::from(r.link_version)
    {
        return Ok(false);
    }
    let p = Policy::read(w)?;
    let Some(c) = tx
        .notice_cursor(w.account_id, w.envelope_id, r.recipient_id_guid)
        .await?
    else {
        return Ok(false);
    };
    Ok(c.generation == n.generation
        && n.generation >= p.generation
        && c.address_version == n.address_version
        && match mail.kind {
            MailKind::Reminder => {
                // An overdue timer will queue the latest occurrence instead.
                let now = millis(now);
                next_notice(&c, &p, now).is_none_or(|(_, at, _)| at > now)
                    && p.delay.is_some()
                    && n.occurrence == c.next_index - 1
                    && c.warned_at.is_none_or(|at| {
                        p.reminder_at(&NoticeCursor {
                            next_index: n.occurrence,
                            ..c
                        })
                        .is_some_and(|due| due > at)
                    })
            }
            MailKind::Warning => p.warning_at().is_some() && c.warned_at.is_some(),
            _ => false,
        })
}
