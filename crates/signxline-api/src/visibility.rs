//! Recipient rights never come from the sender used to load a signing session.
use crate::write::Fresh;
pub use signxline_core::visibility::{AccessPair, Audience};
use signxline_store::DocumentRow;
use std::collections::HashSet;

impl Fresh {
    pub fn visible_documents(&self, audience: Audience) -> Vec<&DocumentRow> {
        let allowed = match audience {
            Audience::None => return vec![],
            Audience::Manager if self.session.is_none() => None,
            Audience::Manager => return vec![],
            Audience::Recipient(g, v) => {
                if !self.recipients.iter().any(|r| {
                    r.envelope_id == self.envelope.id
                        && r.recipient_id_guid == g
                        && r.auth_version == v
                }) {
                    return vec![];
                }
                self.workflow
                    .as_ref()
                    .filter(|w| w.visibility_enabled)
                    .map(|_| {
                        self.access
                            .iter()
                            .filter(|a| a.recipient_guid == g && a.allowed)
                            .map(|a| a.document_id)
                            .collect::<HashSet<_>>()
                    })
            }
        };
        self.documents
            .iter()
            .filter(|d| {
                d.envelope_id == self.envelope.id
                    && allowed
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&d.document_id))
            })
            .collect()
    }
}
