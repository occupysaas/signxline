//! The errors of the signing API: `{"error": code}`. The page holds the words.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;
use signxline_api::ApiError;
use signxline_api::write::WriteError;
use signxline_oauth::RetryAfter;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SigningError {
    UnknownLink,
    /// The session has ended, or the cookie isn't its own.
    SessionOver {
        /// Where a page opened by a view goes.
        redirect: Option<String>,
    },
    NoCookie,
    WrongCode,
    /// The step isn't reached, or is over. The page asks for the state.
    WrongStep,
    InvalidValue,
    MissingValues,
    BadImage,
    Conflict,
    TooManyRequests(RetryAfter),
    /// A fault of the server, logged already. No code: there is nothing the
    /// page can do.
    Fault(StatusCode),
}

impl SigningError {
    fn parts(&self) -> (StatusCode, &'static str) {
        match self {
            SigningError::UnknownLink => (StatusCode::NOT_FOUND, "unknown_link"),
            SigningError::SessionOver { .. } => (StatusCode::UNAUTHORIZED, "session_over"),
            SigningError::NoCookie => (StatusCode::UNAUTHORIZED, "no_cookie"),
            SigningError::WrongCode => (StatusCode::FORBIDDEN, "wrong_code"),
            SigningError::WrongStep => (StatusCode::CONFLICT, "wrong_step"),
            SigningError::InvalidValue => (StatusCode::BAD_REQUEST, "invalid_value"),
            SigningError::MissingValues => (StatusCode::BAD_REQUEST, "missing_values"),
            SigningError::BadImage => (StatusCode::BAD_REQUEST, "bad_image"),
            SigningError::Conflict => (StatusCode::CONFLICT, "conflict"),
            SigningError::TooManyRequests(_) => {
                (StatusCode::TOO_MANY_REQUESTS, "too_many_requests")
            }
            SigningError::Fault(status) => (*status, ""),
        }
    }
}

impl From<ApiError> for SigningError {
    fn from(e: ApiError) -> SigningError {
        SigningError::Fault(e.into_response().status())
    }
}

impl From<WriteError> for SigningError {
    fn from(e: WriteError) -> SigningError {
        match e {
            WriteError::Lost => SigningError::Conflict,
            WriteError::SessionOver => SigningError::SessionOver { redirect: None },
            WriteError::Barred(_) => SigningError::WrongStep,
            WriteError::Refused(e) | WriteError::AtCommit(e) => e.into(),
        }
    }
}

impl IntoResponse for SigningError {
    fn into_response(self) -> Response {
        let (status, code) = self.parts();
        if let SigningError::Fault(_) = self {
            return status.into_response();
        }
        let mut body = json!({ "error": code });
        let mut wait = None;
        match self {
            SigningError::SessionOver { redirect: Some(to) } => body["redirect"] = to.into(),
            SigningError::TooManyRequests(RetryAfter(secs)) => wait = Some(secs),
            _ => {}
        }
        let mut answer = (status, Json(body)).into_response();
        if let Some(secs) = wait {
            let headers = answer.headers_mut();
            headers.insert(header::RETRY_AFTER, HeaderValue::from(secs));
        }
        answer
    }
}
