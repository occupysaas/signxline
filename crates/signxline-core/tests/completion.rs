use signxline_core::completion::project;
use signxline_core::envelope::{
    Action, EnvelopeState, EnvelopeStatus, Folder, RecipientKind, RecipientState, RecipientStatus,
    apply,
};
use time::OffsetDateTime;

fn t(s: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_800_000_000 + s).unwrap()
}

/// Applies an action that must succeed and returns the new state.
fn step(state: &EnvelopeState, action: Action, at: i64) -> EnvelopeState {
    apply(state, &action, t(at)).unwrap().state
}

/// Sent to a signer (1), a certified delivery (2) and a carbon copy (3) of
/// a later routing order.
fn sent() -> EnvelopeState {
    let recipients = vec![
        RecipientState::new(1, RecipientKind::Signer, Some(1)),
        RecipientState::new(2, RecipientKind::CertifiedDelivery, Some(2)),
        RecipientState::new(3, RecipientKind::CarbonCopy, Some(3)),
    ];
    step(&EnvelopeState::draft(true, recipients), Action::Send, 0)
}

fn signed() -> EnvelopeState {
    let state = step(&sent(), Action::Delivered { recipient_id: 1 }, 10);
    step(&state, Action::Completed { recipient_id: 1 }, 20)
}

fn all_acted() -> EnvelopeState {
    step(&signed(), Action::Delivered { recipient_id: 2 }, 30)
}

#[test]
fn project_equals_finalize() {
    let state = all_acted();
    let projected = project(&state, t(40)).unwrap();
    assert_eq!(projected, step(&state, Action::Finalize, 40));

    assert_eq!(projected.status, EnvelopeStatus::Completed);
    assert_eq!(projected.status_times.completed, Some(t(40)));
    let copy = &projected.recipients[2];
    assert_eq!(copy.status, RecipientStatus::Completed);
    assert_eq!(copy.status_times.sent, Some(t(40)));
    assert_eq!(copy.status_times.completed, Some(t(40)));
}

#[test]
fn project_refuses() {
    let draft = EnvelopeState::draft(true, vec![]);
    assert_eq!(project(&draft, t(40)), None);
    // The signer, then the certified delivery, still has to act.
    assert_eq!(project(&sent(), t(40)), None);
    assert_eq!(project(&signed(), t(40)), None);

    let void = Action::Void {
        reason: "wrong price".into(),
    };
    assert_eq!(project(&step(&all_acted(), void, 35), t(40)), None);
    let binned = step(&all_acted(), Action::Move(Folder::RecycleBin), 35);
    assert_eq!(project(&binned, t(40)), None);
    let declined = step(&sent(), Action::Declined { recipient_id: 1 }, 5);
    assert_eq!(project(&declined, t(40)), None);
    let completed = step(&all_acted(), Action::Finalize, 35);
    assert_eq!(project(&completed, t(40)), None);
}
