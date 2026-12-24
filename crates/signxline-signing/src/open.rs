//! `POST /signing/api/sessions`: a token becomes a session and its cookie. And
//! the pages that ask for it.

use std::sync::Arc;

use axum::Json;
use axum::extract::rejection::{JsonRejection, PathRejection};
use axum::extract::{Path, State as Shared};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;
use signxline_api::entry::{self, Door, Opened, Opening};
use signxline_api::views::{framed_by, return_to};
use signxline_core::Secret;
use signxline_oauth::random;

use crate::error::SigningError;
use crate::routes::Peer;
use crate::session::{self, At, Visit, fault};
use crate::state::{SigningState, State, Step};

/// The body. No `Debug`: the token opens the envelope.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Open {
    kind: Kind,
    token: Secret,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Link,
    View,
}

pub(crate) async fn open(
    Shared(state): Shared<Arc<SigningState>>,
    Peer(peer): Peer,
    body: Result<Json<Open>, JsonRejection>,
) -> Result<Response, SigningError> {
    let Ok(Json(Open { kind, token })) = body else {
        return Err(SigningError::InvalidValue);
    };
    let door = match kind {
        Kind::Link => Door::Link,
        Kind::View => Door::View,
    };
    let client_ip = peer.map(|peer| peer.ip().to_string());
    let opened = match entry::open(&state.api, door, token.expose(), client_ip).await? {
        Opening::Opened(opened) => *opened,
        // No session, no name: only that nothing is left to do.
        Opening::Ended => {
            let done = State::only(Step::Done, state.api.session_idle);
            return Ok(Json(json!({ "state": done })).into_response());
        }
        Opening::Spent(view) => {
            let redirect = return_to(&view, "ttl_expired");
            return Ok(Json(json!({ "redirect": redirect })).into_response());
        }
        Opening::Unknown => return Err(SigningError::UnknownLink),
    };
    let Opened {
        session,
        secret,
        writer,
        view,
    } = opened;
    let framed = view.is_some_and(|view| !view.frame_ancestors.is_empty());
    let cookie = session::cookie(&state.config, session.id, &secret, framed);
    let now = Visit::of(&state, writer).await?.state(&state).await?;
    let body = Json(json!({ "id": session.id, "state": now }));
    Ok((StatusCode::CREATED, [(header::SET_COOKIE, cookie)], body).into_response())
}

/// The page at the address of an invitation. Nothing is read or changed, so
/// that a mail scanner that follows the link leaves no trace.
pub(crate) async fn link_page() -> Response {
    page("'none'")
}

/// By name, as [`At`]. No `Debug`: the token opens the envelope.
#[derive(Deserialize)]
pub(crate) struct OfView {
    token: String,
}

/// The page at the URL of a view. It reads who may frame it, and changes
/// nothing. A view that was used or has expired keeps its frame: the page goes
/// back to the sender's app inside it.
pub(crate) async fn view_page(
    Shared(state): Shared<Arc<SigningState>>,
    of: Result<Path<OfView>, PathRejection>,
) -> Result<Response, SigningError> {
    let Ok(Path(OfView { token })) = of else {
        return Ok(page("'none'"));
    };
    let mut tx = state.api.store.begin().await.map_err(fault)?;
    let view = tx.recipient_view(random::hash(&token)).await;
    let view = view.map_err(fault)?;
    tx.rollback().await.map_err(fault)?;
    let ancestors = view.map(|view| view.frame_ancestors).unwrap_or_default();
    Ok(page(&framed_by(&ancestors, state.api.dev)))
}

/// The page at a session's own address, for a reload: framed as the view that
/// opened the session. The ID opens nothing, so no cookie is asked for.
pub(crate) async fn session_page(
    Shared(state): Shared<Arc<SigningState>>,
    at: Result<Path<At>, PathRejection>,
) -> Result<Response, SigningError> {
    let Ok(Path(At { id })) = at else {
        return Ok(page("'none'"));
    };
    let mut tx = state.api.store.begin().await.map_err(fault)?;
    let ancestors = tx.session_frame_ancestors(id).await.map_err(fault)?;
    tx.rollback().await.map_err(fault)?;
    Ok(page(&framed_by(&ancestors, state.api.dev)))
}

/// The page, which `ancestors` may frame.
///
/// The app itself comes later (Plan 1.5 Task 9).
fn page(ancestors: &str) -> Response {
    let policy = format!(
        "default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors {ancestors}"
    );
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8".to_owned()),
        (header::CONTENT_SECURITY_POLICY, policy),
    ];
    let page = "<!doctype html><html lang=\"en\"><title>signxline</title>\
                <p>The signing app is not part of this build.</p></html>";
    (StatusCode::SERVICE_UNAVAILABLE, headers, page).into_response()
}
