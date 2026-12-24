//! How a signer comes in (Plan 1.5 spec §5): opening a link or a view
//! ([`open`]), the access code ([`enter_code`]) and leaving ([`leave`]).
//!
//! These are the only ways to write for a signer before their turn and before
//! the access code. None takes the caller's word for what happened: each does
//! it itself and records it in the same transaction. They tell nothing of the
//! envelope and change none of its rows, so the envelope keeps its version. The
//! audit chain can't fork, since the store locks the envelope's row before the
//! session's.

use std::collections::BTreeMap;
use std::sync::Arc;

use signxline_core::envelope::{Action, Effect, RecipientStatus, apply};
use signxline_core::{Secret, UserId};
use signxline_oauth::password::verify_password;
use signxline_oauth::random;
use signxline_store::{
    Checked, CodeAttempt, LinkUse, RecipientAt, RecipientRow, RecipientViewRow, SessionGrant,
    Settled, SigningSessionRow, Tx, ViewUse, Viewer,
};
use tracing::Instrument;
use uuid::Uuid;

use crate::connect;
use crate::envelopes::{now_millis, store_error};
use crate::error::ApiError;
use crate::state::ApiState;
use crate::views::return_to;
use crate::write::{Fresh, Target, WriteError, Writer, append_audit, audit_effect, check_session};

/// What a token is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    /// An invitation's link.
    Link,
    /// A recipient view.
    View,
}

/// A session as [`open`] has just made it.
pub struct Opened {
    pub session: SigningSessionRow,
    /// The session's secret, for its cookie. Only its hash is stored.
    pub secret: Secret,
    pub writer: Writer,
    /// The view it was opened by.
    pub view: Option<RecipientViewRow>,
}

/// What became of a token.
pub enum Opening {
    Opened(Box<Opened>),
    /// A link that worked once. There is nothing left to sign, and no more is
    /// told.
    Ended,
    /// A view that was opened before or has expired: its page goes back to the
    /// sender's app.
    Spent(Box<RecipientViewRow>),
    Unknown,
}

/// What became of a code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeEntry {
    Right,
    Wrong,
    /// Not looked at: the signer isn't asked for one now, or can't try any for
    /// a while. [`Fresh::load_for_signer`](crate::write::Fresh::load_for_signer)
    /// says which.
    NotTried,
}

/// Opens a session with `token`, and records it.
pub async fn open(
    state: &ApiState,
    door: Door,
    token: &str,
    client_ip: Option<String>,
) -> Result<Opening, WriteError> {
    let (id, secret) = (Uuid::new_v4(), random::token());
    let (token, hash) = (random::hash(token), random::hash(secret.expose()));
    let now = now_millis(&*state.oauth.clock);
    let mut tx = state.store.begin().await.map_err(store_error)?;
    let (action, session, at, view) = match door {
        Door::Link => {
            let used = tx.open_signing_link(token, id, hash, now).await;
            match used.map_err(store_error)? {
                LinkUse::Opened(session, at) => ("link_opened", *session, at, None),
                LinkUse::Ended => return Ok(Opening::Ended),
                LinkUse::Unknown => return Ok(Opening::Unknown),
            }
        }
        Door::View => {
            let used = tx.open_recipient_view(token, id, hash, now).await;
            match used.map_err(store_error)? {
                ViewUse::Opened(view, session, at) => ("view_opened", *session, at, Some(*view)),
                ViewUse::Spent(view) => return Ok(Opening::Spent(Box::new(view))),
                ViewUse::Unknown => return Ok(Opening::Unknown),
            }
        }
    };
    let grant = SessionGrant {
        session: id,
        secret_hash: hash,
        at,
    };
    let writer = signer(&mut *tx, grant).await?;
    let target = Target {
        state,
        writer: &writer,
        envelope_id: at.envelope,
        now,
        client_ip,
    };
    record(&mut *tx, &target, &at, &[action]).await?;
    commit(tx).await?;
    Ok(Opening::Opened(Box::new(Opened {
        session,
        secret,
        writer,
        view,
    })))
}

/// The signer whose session `id` holds, for whoever has its secret; else
/// [`WriteError::SessionOver`]. This says nothing about how far they are.
pub async fn resume(
    state: &ApiState,
    id: Uuid,
    secret_hash: [u8; 32],
) -> Result<Writer, WriteError> {
    let now = now_millis(&*state.oauth.clock);
    let mut tx = state.store.begin().await.map_err(store_error)?;
    let held = tx.signing_session(id, secret_hash, state.session_idle, now);
    let (_, at) = held
        .await
        .map_err(store_error)?
        .ok_or(WriteError::SessionOver)?;
    let grant = SessionGrant {
        session: id,
        secret_hash,
        at,
    };
    let writer = signer(&mut *tx, grant).await?;
    commit(tx).await?;
    Ok(writer)
}

/// Where the page of the session `id` goes with `event`, or at a session that
/// doesn't hold, without one, with the event that fits. None without a view,
/// and for whoever hasn't the session's secret.
pub async fn way_back(
    state: &ApiState,
    id: Uuid,
    secret_hash: [u8; 32],
    event: Option<&str>,
) -> Result<Option<String>, ApiError> {
    let mut tx = state.store.begin().await.map_err(store_error)?;
    let found = tx.session_for_redirect(id, secret_hash).await;
    let Some((session, at)) = found.map_err(store_error)? else {
        return Ok(None);
    };
    let view = match session.view {
        Some(hash) => tx.recipient_view(hash).await.map_err(store_error)?,
        None => None,
    };
    let Some(view) = view else {
        return Ok(None);
    };
    let event = match event {
        Some(event) => event,
        // The sender has changed the recipient.
        None if session.auth_version != at.auth_version => "exception",
        None if session.ended_at.is_none() => "session_timeout",
        None if session.read_only => "viewing_complete",
        None => match recipient(&mut *tx, &at).await?.status {
            RecipientStatus::Completed => "signing_complete",
            RecipientStatus::Declined => "decline",
            _ => "cancel",
        },
    };
    Ok(Some(return_to(&view, event)))
}

/// Takes `code` as the signer `writer` typed it. The attempt is counted and
/// committed before the code is looked at, so that codes tried at once all
/// count (spec §5.4).
///
/// It goes on when the caller doesn't wait for it: whoever hangs up can't keep
/// a wrong code out of the trail.
pub async fn enter_code(
    state: Arc<ApiState>,
    writer: Writer,
    client_ip: Option<String>,
    code: Secret,
) -> Result<CodeEntry, WriteError> {
    let entry = async move { try_code(&state, &writer, client_ip, code).await };
    tokio::spawn(entry.in_current_span())
        .await
        .map_err(|e| ApiError::internal("access code task", &e))?
}

async fn try_code(
    state: &ApiState,
    writer: &Writer,
    client_ip: Option<String>,
    code: Secret,
) -> Result<CodeEntry, WriteError> {
    let grant = grant(writer)?;
    let mut target = Target::new(state, writer, grant.at.envelope, client_ip);
    let idle = state.session_idle;
    let mut tx = state.store.begin().await.map_err(store_error)?;
    check_session(&mut *tx, &target, &grant).await?;
    let attempt = tx.begin_code_attempt(&grant, idle, target.now).await;
    let CodeAttempt::Allowed { number, hash, .. } = attempt.map_err(store_error)? else {
        return Ok(CodeEntry::NotTried);
    };
    commit(tx).await?;

    // Codes are not case-sensitive (D-0152). One from before that was so is
    // stored as it was typed.
    let check = move || {
        let lower = code.expose().to_lowercase();
        verify_password(&hash, code.expose())
            || lower != code.expose() && verify_password(&hash, &lower)
    };
    let right = tokio::task::spawn_blocking(check)
        .await
        .map_err(|e| ApiError::internal("access code check", &e))?;

    target.stamp();
    let mut tx = state.store.begin().await.map_err(store_error)?;
    let settled = tx.settle_code_attempt(&grant, idle, target.now, number, right);
    let settled = settled.await.map_err(store_error)?;
    let (entry, actions): (_, &[&'static str]) = match settled {
        Settled::Right => (Ok(CodeEntry::Right), &["access_code_accepted"]),
        Settled::Wrong { locks: false } => (Ok(CodeEntry::Wrong), &["access_code_failed"]),
        Settled::Wrong { locks: true } => (
            Ok(CodeEntry::Wrong),
            &["access_code_failed", "recipient_locked"],
        ),
        Settled::Over => (Err(WriteError::SessionOver), &[]),
        // The recipient went meanwhile, and the attempt with them.
        Settled::Refused => return Err(WriteError::SessionOver),
    };
    record(&mut *tx, &target, &grant.at, actions).await?;
    if settled == (Settled::Wrong { locks: true }) {
        announce_lock(&mut *tx, &target, &grant.at).await?;
    }
    commit(tx).await?;
    entry
}

/// Queues Connect's `recipient-authenticationfailed` in `tx`: once, at the lock.
/// The trail has its own events for the codes, so the core's isn't added.
async fn announce_lock(
    tx: &mut (dyn Tx + '_),
    target: &Target<'_>,
    at: &RecipientAt,
) -> Result<(), ApiError> {
    let fresh = Fresh::read_held(&mut *tx, target).await?;
    let action = Action::AuthenticationFailed {
        recipient_id: at.recipient,
    };
    // Refused once they or the envelope have finished. The code is still asked
    // for then, but nobody waits for them any more.
    let Ok(next) = apply(&fresh.state(), &action, target.now) else {
        return Ok(());
    };
    let events: Vec<_> = next
        .effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Connect {
                event,
                recipient_id,
            } => Some((event, recipient_id)),
            _ => None,
        })
        .collect();
    connect::enqueue(tx, target, fresh.envelope.sender_user_id, &events).await
}

/// Ends the session of the target's signer, who leaves.
pub async fn leave(target: &Target<'_>) -> Result<(), WriteError> {
    let grant = grant(target.writer)?;
    let mut tx = target.state.store.begin().await.map_err(store_error)?;
    check_session(&mut *tx, target, &grant).await?;
    let ended = tx.end_signing_session(&grant, target.state.session_idle, target.now);
    if ended.await.map_err(store_error)? == Checked::Refused {
        return Err(WriteError::SessionOver);
    }
    commit(tx).await
}

fn grant(writer: &Writer) -> Result<SessionGrant, ApiError> {
    writer
        .signer
        .ok_or_else(|| ApiError::internal("entry", &"a signer without a session"))
}

fn gone() -> ApiError {
    ApiError::internal("entry", &"a session without its envelope")
}

/// Who may see every envelope: only for the server's own reads, whose answers
/// the signer doesn't get.
fn anyone() -> Viewer {
    Viewer {
        user: UserId::new(),
        admin: true,
    }
}

async fn recipient(tx: &mut (dyn Tx + '_), at: &RecipientAt) -> Result<RecipientRow, ApiError> {
    let rows = tx.recipients(at.account, &anyone(), at.envelope).await;
    let mut rows = rows.map_err(store_error)?.into_iter();
    rows.find(|r| r.recipient_id_guid == at.guid)
        .ok_or_else(gone)
}

/// The writer that the signer of `grant` is.
async fn signer(tx: &mut (dyn Tx + '_), grant: SessionGrant) -> Result<Writer, ApiError> {
    let at = grant.at;
    let anyone = anyone();
    let account = tx.get_account(at.account).await.map_err(store_error)?;
    let envelope = tx.get_envelope(at.account, at.envelope, &anyone).await;
    let name = recipient(&mut *tx, &at).await?.name;
    Ok(Writer::recipient(
        account.ok_or_else(gone)?,
        envelope
            .map_err(store_error)?
            .ok_or_else(gone)?
            .sender_user_id,
        grant,
        &name,
    ))
}

/// Adds `actions` of the recipient `at` to the envelope's trail in `tx`, which
/// holds the lock of the envelope's row.
async fn record(
    tx: &mut (dyn Tx + '_),
    target: &Target<'_>,
    at: &RecipientAt,
    actions: &[&'static str],
) -> Result<(), ApiError> {
    let status = tx
        .get_envelope(at.account, at.envelope, &target.writer.viewer)
        .await
        .map_err(store_error)?
        .ok_or(ApiError::EnvelopeDoesNotExist)?
        .status;
    let details = BTreeMap::from([("recipient_id".to_owned(), at.recipient.to_string())]);
    let events = actions
        .iter()
        .map(|action| (audit_effect(action, details.clone()), status));
    append_audit(tx, target, events.collect()).await
}

async fn commit(tx: Box<dyn Tx + '_>) -> Result<(), WriteError> {
    tx.commit()
        .await
        .map_err(|e| WriteError::AtCommit(ApiError::internal("store commit", &e)))
}
