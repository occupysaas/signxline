use super::PgTx;
use crate::envelopes::{u64_from_db, u64_to_db};
use crate::time_text::{json, to_json};
use crate::{StoreError, WorkflowRow, WorkflowTx};
use async_trait::async_trait;
use signxline_core::{AccountId, EnvelopeId};
use sqlx::Row;

#[async_trait]
impl WorkflowTx for PgTx {
    async fn workflow(
        &mut self,
        account: AccountId,
        id: EnvelopeId,
    ) -> Result<Option<WorkflowRow>, StoreError> {
        // Read both markers in one snapshot, including an envelope missing its policy.
        let Some(r) = sqlx::query(
            "SELECT e.policy_version, w.* FROM envelope e
             LEFT JOIN workflow w ON w.envelope_id=e.id
             WHERE e.account_id=$1 AND e.id=$2",
        )
        .bind(account.to_string())
        .bind(id.to_string())
        .fetch_optional(&mut *self.tx)
        .await?
        else {
            return Ok(None);
        };
        let version: i64 = r.try_get("policy_version")?;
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
        row.validate()?;
        Ok(Some(row))
    }

    async fn put_workflow(&mut self, row: &WorkflowRow) -> Result<(), StoreError> {
        row.validate()?;
        let generation = u64_to_db(row.generation)?;
        let changed = sqlx::query(
            "UPDATE envelope SET policy_version=$1
             WHERE account_id=$2 AND id=$3 AND policy_version=$4
             AND policy_version=COALESCE((SELECT generation FROM workflow
                 WHERE envelope_id=envelope.id),0)",
        )
        .bind(generation)
        .bind(row.account_id.to_string())
        .bind(row.envelope_id.to_string())
        .bind(generation - 1)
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
}
