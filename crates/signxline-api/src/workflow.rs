//! Workflow resources share the envelope's optimistic write and audit.
use crate::{
    error::ApiError,
    write::{Change, Fresh, audit_effect, route_plan},
};
use ApiError::{
    InvalidRequestParameter as Invalid, ResourceNotFound as Missing,
    WorkflowUpdateNotAllowed as Frozen,
};
use serde::Deserialize;
use serde_json::{Value, json};
pub use signxline_core::workflow::DelayRule;
use signxline_core::{
    envelope::{EnvelopeStatus, Folder, RecipientState, RecipientStatus},
    workflow::GateState,
};
use signxline_store::StepRow;
use time::{Date, Duration, OffsetDateTime, format_description::well_known::Rfc3339};

fn digits(s: &str) -> Result<u32, ApiError> {
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Invalid);
    }
    s.parse().map_err(|_| Invalid)
}

fn midnight(s: &str) -> Result<OffsetDateTime, ApiError> {
    let (y, m, d) = if let [y, m, d] = s.split('-').collect::<Vec<_>>()[..] {
        (y, m, d)
    } else if let [m, d, y] = s.split('/').collect::<Vec<_>>()[..] {
        (y, m, d)
    } else {
        return Err(Invalid);
    };
    if (y.len(), m.len(), d.len()) != (4, 2, 2) {
        return Err(Invalid);
    }
    Ok(Date::from_calendar_date(
        digits(y)? as i32,
        (digits(m)? as u8).try_into().map_err(|_| Invalid)?,
        digits(d)? as u8,
    )
    .map_err(|_| Invalid)?
    .midnight()
    .assume_utc())
}

pub fn parse_rule(
    delay: Option<&str>,
    resume_date: Option<&str>,
    now: OffsetDateTime,
    schedule: bool,
) -> Result<DelayRule, ApiError> {
    let limit = Duration::days(30);
    match (delay, resume_date) {
        (Some(raw), None) => {
            let (days, clock) = match raw.split_once('.') {
                Some((days, clock)) => (digits(days)?, clock),
                None => (0, raw),
            };
            let [h, m, s] = clock.split(':').collect::<Vec<_>>()[..] else {
                return Err(Invalid);
            };
            if h.len() > 2 || m.len() != 2 || s.len() != 2 {
                return Err(Invalid);
            }
            let (h, m, s) = (digits(h)?, digits(m)?, digits(s)?);
            if days > 30 || h > 23 || m > 59 || s > 59 {
                return Err(Invalid);
            }
            let span = Duration::seconds((days * 86400 + h * 3600 + m * 60 + s).into());
            if span.is_zero() || span > limit || now.checked_add(span).is_none() {
                return Err(Invalid);
            }
            Ok(DelayRule::Duration(span))
        }
        (None, Some(raw)) => {
            let at = if schedule && raw.len() == 10 {
                midnight(raw)?
            } else {
                OffsetDateTime::parse(raw, &Rfc3339).map_err(|_| Invalid)?
            };
            if at - now > limit || (schedule && at <= now) {
                return Err(Invalid);
            }
            Ok(DelayRule::Instant(at))
        }
        _ => Err(Invalid),
    }
}

#[derive(Deserialize)]
/// Read-only fields of our own answers are ignored, as unknown ones are.
#[serde(rename_all = "camelCase")]
pub struct WorkflowInput {
    workflow_status: Option<String>,
    workflow_steps: Option<Vec<StepInput>>,
    #[serde(default, deserialize_with = "crate::fields::asks")]
    scheduled_sending: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepInput {
    action: String,
    trigger_on_item: String,
    #[serde(default, deserialize_with = "crate::model::opt_str_or_num")]
    item_id: Option<String>,
    status: Option<String>,
    #[serde(default, deserialize_with = "crate::fields::asks")]
    delayed_routing: bool,
    #[serde(default, deserialize_with = "crate::fields::asks")]
    recipient_routing: bool,
}

impl StepInput {
    fn row(self) -> Result<StepRow, ApiError> {
        if self.delayed_routing {
            return Err(ApiError::NotImplementedInThisRelease {
                field: "delayedRouting",
            });
        }
        if self.recipient_routing {
            return Err(ApiError::NotImplementedInThisRelease {
                field: "recipientRouting",
            });
        }
        if self.action != "pause_before"
            || self.trigger_on_item != "routing_order"
            || self.status.is_some_and(|s| s != "pending")
        {
            return Err(Invalid);
        }
        Ok(StepRow {
            step_id: uuid::Uuid::new_v4().to_string(),
            routing_order: digits(&self.item_id.ok_or(Invalid)?)?,
            rule: json!({"version":1}),
            status: GateState::Pending,
            triggered_at: None,
            resume_at: None,
            completed_at: None,
            selected_rule_order: None,
            selected_label: None,
        })
    }
}

pub(crate) fn validate_graph(steps: &[StepRow], actors: &[RecipientState]) -> Result<(), ApiError> {
    let mut orders = std::collections::BTreeSet::new();
    for s in steps {
        if !orders.insert(s.routing_order)
            || !actors
                .iter()
                .any(|r| r.kind.can_act() && r.routing_order == s.routing_order)
        {
            return Err(Invalid);
        }
    }
    Ok(())
}

fn initial(f: &Fresh) -> bool {
    f.workflow
        .as_ref()
        .is_some_and(|p| p.definition["initialPause"] == true)
}
pub(crate) fn present(f: &Fresh) -> bool {
    !f.steps.is_empty()
        || initial(f)
        || f.workflow.as_ref().is_some_and(|p| {
            p.manual_hold || p.send_due.is_some() || p.definition.get("scheduledSending").is_some()
        })
}

fn step_value(s: &StepRow) -> Result<Value, ApiError> {
    let status = match s.status {
        GateState::Pending => "pending",
        GateState::Waiting => "paused",
        GateState::Released | GateState::Skipped => "completed",
    };
    let mut value = json!({"workflowStepId":s.step_id,"itemId":s.routing_order.to_string(),"action":"pause_before","triggerOnItem":"routing_order","status":status});
    for (key, at) in [
        ("triggeredDate", s.triggered_at),
        ("completedDate", s.completed_at),
        ("resumeDate", s.resume_at),
    ] {
        if let Some(ms) = at {
            let t = OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
                .map_err(|_| ApiError::Internal)?;
            value[key] = crate::model::date_time(t)?.into();
        }
    }
    Ok(value)
}

fn definition(steps: &[StepRow], status: &str) -> Result<Value, ApiError> {
    let values = steps
        .iter()
        .map(step_value)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"workflowStatus":status,"workflowSteps":values}))
}
pub fn read_definition(f: &Fresh) -> Result<Value, ApiError> {
    if !present(f) {
        return Err(Missing);
    }
    let p = f.workflow.as_ref().ok_or(ApiError::Internal)?;
    let status = match p.phase.as_str() {
        "draft" if initial(f) => "paused",
        "draft" => "pending",
        "waiting" => "paused",
        _ if p.manual_hold => "paused",
        "completed" | "voided" | "declined" => "completed",
        _ => "in_progress",
    };
    let mut v = definition(&f.steps, status)?;
    if let Some(id) = &p.current_step_id {
        v["currentWorkflowStepId"] = json!(id)
    }
    Ok(v)
}

pub fn get_step(f: &Fresh, id: &str) -> Result<Value, ApiError> {
    step_value(f.steps.iter().find(|s| s.step_id == id).ok_or(Missing)?)
}

pub(crate) struct Edit {
    pub steps: Vec<StepRow>,
    pub paused: bool,
}

fn edit<T>(
    f: &Fresh,
    mut steps: Vec<StepRow>,
    paused: bool,
    value: T,
) -> Result<Change<T>, ApiError> {
    if f.envelope.status != EnvelopeStatus::Created
        || f.envelope.folder == Folder::RecycleBin
        || f.envelope.sent_at.is_some()
    {
        return Err(Frozen);
    }
    steps.sort_by_key(|s| s.routing_order);
    let mut c = f.unchanged().with(value);
    validate_graph(&steps, &c.state.recipients)?;
    c.state.route_plan = route_plan(&steps, &f.recipients);
    c.definition = Some(Edit { steps, paused });
    c.events.push((
        audit_effect("workflow_update", Default::default()),
        f.envelope.status,
    ));
    Ok(c)
}
pub fn replace_definition(f: &Fresh, input: WorkflowInput) -> Result<Change<Value>, ApiError> {
    if input.scheduled_sending {
        return Err(ApiError::NotImplementedInThisRelease {
            field: "scheduledSending",
        });
    }
    let paused = match input.workflow_status.as_deref() {
        Some("paused") => true,
        None | Some("pending") => false,
        _ => return Err(Invalid),
    };
    let mut steps = input
        .workflow_steps
        .into_iter()
        .flatten()
        .map(StepInput::row)
        .collect::<Result<Vec<_>, _>>()?;
    if !paused && steps.is_empty() {
        return Err(Invalid);
    }
    for s in &mut steps {
        if let Some(old) = f
            .steps
            .iter()
            .find(|old| old.routing_order == s.routing_order)
        {
            s.step_id.clone_from(&old.step_id)
        }
    }
    steps.sort_by_key(|s| s.routing_order);
    let value = definition(&steps, if paused { "paused" } else { "pending" })?;
    edit(f, steps, paused, value)
}
pub fn delete_definition(f: &Fresh) -> Result<Change<()>, ApiError> {
    if !present(f) {
        return Err(Missing);
    }
    edit(f, vec![], false, ())
}
pub fn create_step(f: &Fresh, input: StepInput) -> Result<Change<Value>, ApiError> {
    let s = input.row()?;
    let value = step_value(&s)?;
    let mut steps = f.steps.clone();
    steps.push(s);
    edit(f, steps, initial(f), value)
}
pub fn put_step(f: &Fresh, id: &str, input: StepInput) -> Result<Change<Value>, ApiError> {
    let mut steps = f.steps.clone();
    let s = steps.iter_mut().find(|s| s.step_id == id).ok_or(Missing)?;
    *s = input.row()?;
    s.step_id = id.into();
    let value = step_value(s)?;
    edit(f, steps, initial(f), value)
}
pub fn delete_step(f: &Fresh, id: &str) -> Result<Change<()>, ApiError> {
    let mut steps = f.steps.clone();
    let i = steps.iter().position(|s| s.step_id == id).ok_or(Missing)?;
    steps.remove(i);
    edit(f, steps, initial(f), ())
}

pub(crate) fn structure_frozen(f: &Fresh) -> bool {
    present(f) && (f.envelope.sent_at.is_some() || armed(f))
}

/// Sent, but not dispatched yet. A draft with a schedule isn't.
fn armed(f: &Fresh) -> bool {
    f.workflow.as_ref().is_some_and(|p| p.phase == "armed")
}

pub(crate) fn check_edit<T>(f: &Fresh, c: &Change<T>) -> Result<(), ApiError> {
    if !present(f) {
        return Ok(());
    }
    if c.resend
        && !f.recipients.iter().any(|r| {
            r.kind.can_act()
                && matches!(r.status, RecipientStatus::Sent | RecipientStatus::Delivered)
        })
    {
        return Err(ApiError::EnvelopeInvalidStatus);
    }
    let armed = armed(f);
    let structure = !c.recipients_added.is_empty()
        || !c.recipients_removed.is_empty()
        || c.state.recipients.iter().any(|r| {
            f.recipients.iter().any(|old| {
                old.recipient_id == r.recipient_id && old.routing_order != r.routing_order
            })
        });
    if armed
        && (c.email_subject.is_some()
            || c.email_blurb.is_some()
            || c.envelope_id_stamping.is_some()
            || c.writes_items()
            || !c.recipients_changed.is_empty())
    {
        return Err(Frozen);
    }
    if armed || f.envelope.sent_at.is_some() {
        if structure
            || c.access.is_some()
            || c.recipients_changed.iter().any(|r| {
                f.recipients.iter().any(|old| {
                    old.recipient_id == r.recipient_id && old.status == RecipientStatus::Delivered
                })
            })
        {
            return Err(Frozen);
        }
    } else if c.definition.is_none() && validate_graph(&f.steps, &c.state.recipients).is_err() {
        return Err(ApiError::RecipientUpdateFailed);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rule_dates() {
        let now = OffsetDateTime::UNIX_EPOCH;
        for v in ["1970-01-31", "01/31/1970", "1970-01-31T01:00:00+01:00"] {
            assert_eq!(
                parse_rule(None, Some(v), now, true).unwrap(),
                DelayRule::Instant(now + Duration::days(30))
            );
        }
        for v in ["1:00:00", "0.01:00:00", "30.00:00:00"] {
            assert!(parse_rule(Some(v), None, now, true).is_ok());
        }
        for v in [
            "0:00:00",
            "24:00:00",
            "30.00:00:01",
            "99999999999999999999999.01:00:00",
            "1:60:00",
            "1:2:03",
        ] {
            assert!(parse_rule(Some(v), None, now, false).is_err());
        }
        for v in ["1970-02-01", "1970-01-01T01:00:00", "1969-12-31T00:00:00Z"] {
            assert!(parse_rule(None, Some(v), now, true).is_err());
        }
        assert!(parse_rule(None, Some("1969-12-31T00:00:00Z"), now, false).is_ok());
        assert!(parse_rule(Some("1:00:00"), Some("1970-01-02"), now, true).is_err());
    }
}
