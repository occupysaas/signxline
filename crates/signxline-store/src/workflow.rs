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
    pub fn validate(&self) -> Result<(), StoreError> {
        // Never interpret a later format as an empty policy.
        for document in std::iter::once(&self.definition).chain(&self.notification) {
            if document.get("version").and_then(Value::as_u64) != Some(1) {
                return Err(StoreError::Db("invalid workflow document".into()));
            }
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
    async fn replace_access(
        &mut self,
        account: AccountId,
        id: EnvelopeId,
        pairs: &[signxline_core::visibility::AccessPair],
    ) -> Result<(), StoreError>;
    async fn workflow(
        &mut self,
        account: AccountId,
        id: EnvelopeId,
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
) -> Result<(), StoreError> {
    if let Some(mut row) = tx.workflow(account, id).await? {
        row.generation = row
            .generation
            .checked_add(1)
            .ok_or_else(|| StoreError::Db("workflow version overflow".into()))?;
        tx.put_workflow(&row).await?;
    }
    Ok(())
}
