use super::PgTx;
use crate::envelopes::{u64_from_db, u64_to_db};
use crate::time_text::{json, to_json};
use crate::{StoreError, WorkflowRow, WorkflowTx};
use async_trait::async_trait;
use signxline_core::visibility::AccessPair;
use signxline_core::{AccountId, EnvelopeId};
use sqlx::Row;

#[async_trait]
impl WorkflowTx for PgTx {
    async fn workflow_at(
        &mut self,
        account: AccountId,
        id: EnvelopeId,
        expected: Option<u64>,
    ) -> Result<Option<WorkflowRow>, StoreError> {
        // Read both markers in one snapshot, including an envelope missing its policy.
        let Some(r) = sqlx::query(
            "SELECT e.policy_version, (e.sent_at IS NOT NULL) AS sent, w.* FROM envelope e
             LEFT JOIN workflow w ON w.envelope_id=e.id
             WHERE e.account_id=$1 AND e.id=$2",
        )
        .bind(account.to_string())
        .bind(id.to_string())
        .fetch_optional(&mut *self.tx)
        .await?
        else {
            if expected.is_some() {
                return Err(StoreError::Conflict("envelope gone".into()));
            }
            return Ok(None);
        };
        let version: i64 = r.try_get("policy_version")?;
        if expected.is_some_and(|v| Some(v) != u64::try_from(version).ok()) {
            return Err(StoreError::Conflict("policy changed".into()));
        }
        let generation: Option<i64> = r.try_get("generation")?;
        match (version, generation) {
            (0, None) => return Ok(None),
            (v, Some(g)) if v == g && v > 0 => {}
            _ => return Err(StoreError::Db("inconsistent workflow version".into())),
        }
        let row = WorkflowRow {
            account_id: account,
            envelope_id: id,
            generation: u64_from_db(version)?,
            definition: json(r.try_get("definition")?)?,
            phase: r.try_get("phase")?,
            current_step_id: r.try_get("current_step_id")?,
            manual_hold: r.try_get("manual_hold")?,
            schedule_ready: r.try_get("schedule_ready")?,
            armed_at: r.try_get("armed_at")?,
            send_due: r.try_get("send_due")?,
            released_at: r.try_get("released_at")?,
            expires_at: r.try_get("expires_at")?,
            notification: r
                .try_get::<Option<String>, _>("notification")?
                .as_deref()
                .map(json)
                .transpose()?,
            visibility_enabled: r.try_get("visibility_enabled")?,
            failure_code: r.try_get("failure_code")?,
        };
        row.validate_sent(r.try_get("sent")?)?;
        Ok(Some(row))
    }

    async fn put_workflow(&mut self, row: &WorkflowRow) -> Result<(), StoreError> {
        row.validate()?;
        let generation = u64_to_db(row.generation)?;
        let changed = sqlx::query(
            "UPDATE envelope SET policy_version=$1
             WHERE account_id=$2 AND id=$3 AND policy_version=$4
             AND (sent_at IS NOT NULL)=$5
             AND policy_version=COALESCE((SELECT generation FROM workflow
                 WHERE envelope_id=envelope.id),0)",
        )
        .bind(generation)
        .bind(row.account_id.to_string())
        .bind(row.envelope_id.to_string())
        .bind(generation - 1)
        .bind(row.phase != "draft")
        .execute(&mut *self.tx)
        .await?;
        if changed.rows_affected() != 1 {
            return Err(StoreError::Conflict("workflow version".into()));
        }
        sqlx::query(
            "INSERT INTO workflow (envelope_id, generation, definition, phase, current_step_id,
                manual_hold, schedule_ready, armed_at, send_due, released_at, expires_at,
                notification, visibility_enabled, failure_code)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
             ON CONFLICT (envelope_id) DO UPDATE SET
                generation=excluded.generation,
                definition=excluded.definition,
                phase=excluded.phase,
                current_step_id=excluded.current_step_id,
                manual_hold=excluded.manual_hold,
                schedule_ready=excluded.schedule_ready,
                armed_at=excluded.armed_at,
                send_due=excluded.send_due,
                released_at=excluded.released_at,
                expires_at=excluded.expires_at,
                notification=excluded.notification,
                visibility_enabled=excluded.visibility_enabled,
                failure_code=excluded.failure_code",
        )
        .bind(row.envelope_id.to_string())
        .bind(generation)
        .bind(to_json(&row.definition))
        .bind(&row.phase)
        .bind(&row.current_step_id)
        .bind(row.manual_hold)
        .bind(row.schedule_ready)
        .bind(row.armed_at)
        .bind(row.send_due)
        .bind(row.released_at)
        .bind(row.expires_at)
        .bind(row.notification.as_ref().map(to_json))
        .bind(row.visibility_enabled)
        .bind(&row.failure_code)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    async fn read_access(
        &mut self,
        account: AccountId,
        id: EnvelopeId,
    ) -> Result<Vec<AccessPair>, StoreError> {
        sqlx::query(
            "SELECT a.* FROM document_access a JOIN envelope e ON e.id=a.envelope_id
             WHERE e.account_id=$1 AND e.id=$2 ORDER BY recipient_guid,document_id",
        )
        .bind(account.to_string())
        .bind(id.to_string())
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|r| {
            Ok(AccessPair {
                recipient_guid: r
                    .try_get::<String, _>("recipient_guid")?
                    .parse()
                    .map_err(|_| StoreError::Db("invalid recipient guid".into()))?,
                document_id: u32::try_from(r.try_get::<i32, _>("document_id")?)
                    .map_err(|_| StoreError::Db("invalid document".into()))?,
                explicit_visible: r.try_get("explicit_visible")?,
                excluded: r.try_get("excluded")?,
                allowed: r.try_get("allowed")?,
            })
        })
        .collect()
    }
    async fn replace_access(
        &mut self,
        account: AccountId,
        id: EnvelopeId,
        generation: u64,
        pairs: &[AccessPair],
    ) -> Result<(), StoreError> {
        // Serialize replacement with send before reading the workflow.
        sqlx::query("SELECT id FROM envelope WHERE account_id=$1 AND id=$2 FOR UPDATE")
            .bind(account.to_string())
            .bind(id.to_string())
            .fetch_optional(&mut *self.tx)
            .await?;
        if !self
            .workflow_at(account, id, Some(generation))
            .await?
            .is_some_and(|w| w.phase == "draft")
        {
            return Err(StoreError::Db("access requires a draft policy".into()));
        }
        sqlx::query("DELETE FROM document_access WHERE envelope_id=$1")
            .bind(id.to_string())
            .execute(&mut *self.tx)
            .await?;
        self.insert_pairs(id, pairs).await
    }
    async fn start_visibility(
        &mut self,
        row: &WorkflowRow,
        pairs: &[AccessPair],
    ) -> Result<(), StoreError> {
        if row.generation != 1 || !row.visibility_enabled {
            return Err(StoreError::Conflict("initial visibility".into()));
        }
        self.put_workflow(row).await?;
        self.insert_pairs(row.envelope_id, pairs).await
    }
}

impl PgTx {
    async fn insert_pairs(
        &mut self,
        id: EnvelopeId,
        pairs: &[AccessPair],
    ) -> Result<(), StoreError> {
        for pair in pairs {
            sqlx::query(
                "INSERT INTO document_access
                 (envelope_id,recipient_guid,document_id,explicit_visible,excluded,allowed)
                 VALUES ($1,$2,$3,$4,$5,$6)",
            )
            .bind(id.to_string())
            .bind(pair.recipient_guid.to_string())
            .bind(
                i32::try_from(pair.document_id)
                    .map_err(|_| StoreError::Db("invalid document".into()))?,
            )
            .bind(pair.explicit_visible)
            .bind(pair.excluded)
            .bind(pair.allowed)
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }
}
