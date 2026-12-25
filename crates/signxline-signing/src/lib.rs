//! The signing (Plan 1.5): how a recipient comes in, by a link or a view, and
//! the mails that bring them.
//!
//! Everything a request reads goes through its session's recipient: no request
//! names an account, an envelope or a recipient. A token, a code or a cookie is
//! in no log, error or `Debug` output.

pub mod access;
pub mod assets;
mod content;
pub mod deliver;
pub mod error;
pub mod open;
pub mod routes;
pub mod session;
pub mod state;

pub use error::SigningError;
pub use routes::router;
pub use session::Signer;
pub use state::{SigningConfig, SigningConfigError, SigningState};
