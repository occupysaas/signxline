//! `POST /signing/api/sessions`: a token becomes a session and its cookie.

use std::sync::Arc;

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Request, State as Shared};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;
use signxline_api::entry::{self, Door, Opened, Opening};
use signxline_api::views::return_to;
use signxline_core::Secret;

use crate::error::SigningError;
use crate::routes::Peer;
use crate::session::{self, Visit};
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

/// The address a signing page is opened at. Nothing is read or changed, so
/// that a mail scanner that follows the link leaves no trace.
///
/// The app itself comes later (Plan 1.5 Task 9).
pub(crate) async fn page(_: Request) -> Response {
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    ];
    let page = "<!doctype html><html lang=\"en\"><title>signxline</title>\
                <p>The signing app is not part of this build.</p></html>";
    (StatusCode::SERVICE_UNAVAILABLE, headers, page).into_response()
}
