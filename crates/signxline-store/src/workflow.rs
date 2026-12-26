//! The policy stored with an envelope. Times are UTC Unix milliseconds.
use crate::StoreError;
use async_trait::async_trait;
use serde_json::Value;
use signxline_core::{AccountId, EnvelopeId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowRow {
    pub account_id: AccountId,
    pub envelope_id: EnvelopeId,
    pub generation: u64,
    pub definition: Value,
    pub phase: String,
    pub current_step_id: Option<String>,
    pub manual_hold: bool,
    pub schedule_ready: bool,
    pub armed_at: Option<i64>,
    pub send_due: Option<i64>,
    pub released_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub notification: Option<Value>,
    pub visibility_enabled: bool,
    pub failure_code: Option<String>,
}

impl WorkflowRow {
    pub(crate) fn validate_sent(&self, sent: bool) -> Result<(), StoreError> {
        if sent != (self.phase != "draft") {
            return Err(StoreError::Db("workflow contradicts sent time".into()));
        }
        self.validate()
    }
    pub fn validate(&self) -> Result<(), StoreError> {
        // Never interpret a later format as an empty policy.
        for document in std::iter::once(&self.definition).chain(&self.notification) {
            if document.get("version").and_then(Value::as_u64) != Some(1) {
                return Err(StoreError::Db("invalid workflow document".into()));
            }
        }
        let released = self.released_at.is_some();
        let valid = match self.phase.as_str() {
            "draft" => {
                !released
                    && self.armed_at.is_none()
                    && self.send_due.is_none()
                    && !self.manual_hold
                    && !self.schedule_ready
            }
            "armed" => {
                !released
                    && self.armed_at.is_some()
                    && (self.manual_hold || self.send_due.is_some())
                    && (!self.schedule_ready || self.manual_hold)
            }
            "waiting" => released && self.current_step_id.is_some(),
            "routing" | "delivered" | "sealing" | "completed" | "declined" => {
                released && !self.manual_hold
            }
            "voided" => !self.manual_hold && (released || self.armed_at.is_some()),
            _ => false,
        };
        if !valid
            || (!released && self.expires_at.is_some())
            || (self.schedule_ready && self.send_due.is_none())
            || (self.send_due.is_some() && self.armed_at.is_none())
            || (self.current_step_id.is_some()
                && !matches!(self.phase.as_str(), "waiting" | "armed"))
        {
            return Err(StoreError::Db("inconsistent workflow phase".into()));
        }
        if self.generation == 0 {
            return Err(StoreError::Db("invalid workflow generation".into()));
        }
        Ok(())
    }
}

#[async_trait]
pub trait WorkflowTx: Send {
    async fn read_access(
        &mut self,
        account: AccountId,
        id: EnvelopeId,
    ) -> Result<Vec<signxline_core::visibility::AccessPair>, StoreError>;
    /// Install the first policy and its matrix together. Only generation one can win.
    async fn start_visibility(
        &mut self,
        row: &WorkflowRow,
        pairs: &[signxline_core::visibility::AccessPair],
    ) -> Result<(), StoreError>;
    async fn replace_access(
        &mut self,
        account: AccountId,
        id: EnvelopeId,
        generation: u64,
        pairs: &[signxline_core::visibility::AccessPair],
    ) -> Result<(), StoreError>;
    async fn workflow(
        &mut self,
        account: AccountId,
        id: EnvelopeId,
    ) -> Result<Option<WorkflowRow>, StoreError> {
        self.workflow_at(account, id, None).await
    }
    async fn workflow_at(
        &mut self,
        account: AccountId,
        id: EnvelopeId,
        expected: Option<u64>,
    ) -> Result<Option<WorkflowRow>, StoreError>;
    /// Write the next generation after winning the envelope version. Roll back on error.
    async fn put_workflow(&mut self, row: &WorkflowRow) -> Result<(), StoreError>;
}

// Completion and ordinary edits share this version check. A losing write never
// gets here, and a failed policy write rolls back with the envelope.
pub(crate) async fn advance(
    tx: &mut dyn WorkflowTx,
    account: AccountId,
    id: EnvelopeId,
    policy: Option<&WorkflowRow>,
) -> Result<(), StoreError> {
    if let Some(row) = policy {
        if (row.account_id, row.envelope_id) != (account, id) {
            return Err(StoreError::Db("wrong workflow owner".into()));
        }
        return tx.put_workflow(row).await;
    }
    if let Some(mut row) = tx.workflow(account, id).await? {
        row.generation = row
            .generation
            .checked_add(1)
            .ok_or_else(|| StoreError::Db("workflow version overflow".into()))?;
        tx.put_workflow(&row).await?;
    }
    Ok(())
}
