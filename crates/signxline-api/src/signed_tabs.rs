//! What a signer finished with, as their tabs keep it (Plan 1.5 spec §6.6),
//! and what the sender had set before, for the form data.
//!
//! The signer's value goes where the sender's was: into `value`, a checkbox's
//! or a radio's `selected`, a list's items, a numerical tab's amount. The
//! sender's goes into `original_value`, of which the store keeps the first. A
//! signature or initials have the ID of their adoption as `value`; no answer
//! shows it.

use std::collections::BTreeMap;

use signxline_core::TabId;
use signxline_core::fields::Value;
use signxline_core::tabs::TabType;
use signxline_core::tabs::numerical::{Numerical, display, parse_amount, stored_text};
use signxline_store::{TabKind, TabRow};
use uuid::Uuid;

use crate::error::ApiError;

const CHECKED: &str = "true";
const NOT_CHECKED: &str = "false";

fn checked_text(checked: bool) -> String {
    if checked { CHECKED } else { NOT_CHECKED }.to_owned()
}

/// The rows of `own`, a signer's tabs, that `values` change, with the values
/// in them. An empty text clears; an unknown field, a value of the wrong type
/// and one that isn't offered are faults, as the values were checked before.
pub(crate) fn filled(
    own: &[TabRow],
    values: &BTreeMap<Uuid, Value>,
) -> Result<Vec<TabRow>, ApiError> {
    let mut out = Vec::with_capacity(values.len());
    for (id, value) in values {
        let tab = own
            .iter()
            .find(|t| t.tab_id == TabId(*id))
            .ok_or_else(|| fault("a value of no tab"))?;
        let TabKind::Tab(tab_type) = tab.tab_type else {
            return Err(fault("a value of a single radio"));
        };
        let mut row = tab.clone();
        let clear = matches!(value, Value::Clear);
        let empty = Value::Text(String::new());
        let value = if clear {
            match tab_type {
                TabType::RadioGroup => {
                    out.extend(radios(own, tab, None)?);
                    continue;
                }
                TabType::Checkbox => &Value::Checked(false),
                TabType::SignHere | TabType::InitialHere => continue,
                _ => &empty,
            }
        } else {
            value
        };
        match (tab_type, value) {
            (TabType::RadioGroup, Value::Text(chosen)) => {
                out.extend(radios(own, tab, Some(chosen))?);
                continue;
            }
            (TabType::Checkbox, Value::Checked(checked)) => {
                row.original_value = Some(checked_text(tab.props.selected.unwrap_or(false)));
                row.props.selected = Some(*checked);
            }
            (TabType::List, Value::Text(chosen)) => {
                row.original_value = Some(tab.value.clone());
                let at = if clear {
                    None
                } else {
                    Some(
                        chosen
                            .parse::<usize>()
                            .ok()
                            .filter(|i| *i < row.props.list_items.len())
                            .ok_or_else(|| fault("unknown list item"))?,
                    )
                };
                for (i, item) in row.props.list_items.iter_mut().enumerate() {
                    item.selected = Some(i) == at;
                }
                row.value = at
                    .map(|i| row.props.list_items[i].value.clone())
                    .unwrap_or_default();
            }
            (TabType::Numerical, Value::Text(text)) => {
                let numerical = row
                    .props
                    .numerical
                    .as_mut()
                    .ok_or_else(|| fault("a numerical tab without its rules"))?;
                row.original_value = Some(numerical.value.map(stored_text).unwrap_or_default());
                numerical.value = amount(text)?;
                row.value = display(numerical);
            }
            (TabType::SignHere | TabType::InitialHere, Value::Adopted(adoption)) => {
                row.original_value = Some(tab.value.clone());
                row.value = adoption.to_string();
            }
            (TabType::SignHere | TabType::InitialHere | TabType::Checkbox, _)
            | (_, Value::Clear | Value::Checked(_) | Value::Adopted(_)) => {
                return Err(fault("a value of the wrong type"));
            }
            (_, Value::Text(text)) => {
                row.original_value = Some(tab.value.clone());
                row.value = text.clone();
            }
        }
        out.push(row);
    }
    Ok(out)
}

/// The selected radio is identified by tab ID even if values repeat.
fn radios(own: &[TabRow], group: &TabRow, chosen: Option<&str>) -> Result<Vec<TabRow>, ApiError> {
    let mut radios: Vec<TabRow> = own
        .iter()
        .filter(|t| t.parent_tab_id == Some(group.tab_id))
        .cloned()
        .collect();
    let at = chosen
        .map(|id| {
            radios
                .iter()
                .position(|r| r.tab_id.to_string() == id)
                .ok_or_else(|| fault("unknown radio"))
        })
        .transpose()?;
    for (i, radio) in radios.iter_mut().enumerate() {
        radio.original_value = Some(checked_text(radio.props.selected.unwrap_or(false)));
        radio.props.selected = Some(Some(i) == at);
    }
    Ok(radios)
}

fn amount(text: &str) -> Result<Option<signxline_core::tabs::numerical::Amount>, ApiError> {
    if text.is_empty() {
        return Ok(None);
    }
    parse_amount(text)
        .map(Some)
        .map_err(|_| fault("a value that is no amount"))
}

/// Names no value.
fn fault(what: &'static str) -> ApiError {
    ApiError::internal("signed tabs", &what)
}

/// What the sender had set, where a signer's value has taken its place.
#[derive(Default)]
pub(crate) struct Originals<'a>(BTreeMap<String, &'a TabRow>);

/// The sender's value of a tab as form data answers it.
pub(crate) struct Original {
    pub value: String,
    /// Of a numerical tab: its amount.
    pub amount: Option<String>,
}

impl<'a> Originals<'a> {
    pub fn of(tabs: &'a [TabRow]) -> Originals<'a> {
        let signed = tabs.iter().filter(|t| t.original_value.is_some());
        Originals(signed.map(|t| (t.tab_id.to_string(), t)).collect())
    }

    /// Of the tab with this `tabId`; none if no signer has written it.
    pub fn tab(&self, tab_id: &str) -> Option<Original> {
        let row = self.0.get(tab_id)?;
        let stored = row.original_value.clone()?;
        let Some(numerical) = &row.props.numerical else {
            return Some(Original {
                value: stored,
                amount: None,
            });
        };
        let before = Numerical {
            value: parse_amount(&stored).ok(),
            ..numerical.clone()
        };
        Some(Original {
            value: display(&before),
            amount: Some(stored),
        })
    }

    /// Of the group of the radios with these `tabId`s: the value of the one
    /// the sender had selected.
    pub fn group<'b>(&self, mut radios: impl Iterator<Item = &'b str>) -> Option<Original> {
        let first = self.0.get(radios.next()?)?;
        let radios = std::iter::once(first).chain(radios.filter_map(|id| self.0.get(id)));
        let value = radios
            .into_iter()
            .find(|r| r.original_value.as_deref() == Some(CHECKED))
            .map(|r| r.value.clone());
        Some(Original {
            value: value.unwrap_or_default(),
            amount: None,
        })
    }
}
