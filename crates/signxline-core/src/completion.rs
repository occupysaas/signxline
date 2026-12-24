//! The state an envelope is completed in (Plan 1.6 spec §4.1).

use time::OffsetDateTime;

use crate::envelope::{Action, EnvelopeState, apply};

/// The state that `Finalize` gives at `now`, for the files that are made
/// before it is applied. `None` if someone still has to act or the envelope
/// is final.
pub fn project(state: &EnvelopeState, now: OffsetDateTime) -> Option<EnvelopeState> {
    let done = apply(state, &Action::Finalize, now).ok()?;
    Some(done.state)
}
