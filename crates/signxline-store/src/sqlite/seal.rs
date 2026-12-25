//! [`SealTx`] on SQLite. The other driver's file is the same but for column types and the row
//! lock, where here the
//! transaction holds the whole database's write lock; change both together.

use async_trait::async_trait;
use signxline_core::{AccountId, SealAuthorityId, SealKeyId};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use time::OffsetDateTime;

use super::{SqliteTx, from_millis, millis, opt_time};
use crate::envelopes::{u64_from_db, u64_to_db};
use crate::time_text::{id, json, to_json};
use crate::{RevokedCertificate, SealAuthority, SealCrl, SealKey, SealTx, StoreError};

pub(super) const AUTHORITY_COLUMNS: &str =
    "id, certificate, private_key, not_before, not_after, replaced_at,
     crl_number, crl, crl_this_update, crl_next_update";

const KEY_COLUMNS: &str = "id, authority_id, account_id, serial, certificate, private_key,
     not_before, not_after, replaced_at, revoked_at";

pub(super) fn authority_row(r: &SqliteRow) -> Result<SealAuthority, StoreError> {
    let crl = match r.try_get::<Option<Vec<u8>>, _>("crl")? {
        Some(der) => Some(SealCrl {
            der,
            this_update: from_millis(r.try_get("crl_this_update")?)?,
            next_update: from_millis(r.try_get("crl_next_update")?)?,
        }),
        None => None,
    };
    Ok(SealAuthority {
        id: id(&r.try_get::<String, _>("id")?)?,
        certificate: r.try_get("certificate")?,
        private_key: json(&r.try_get::<String, _>("private_key")?)?,
        not_before: from_millis(r.try_get("not_before")?)?,
        not_after: from_millis(r.try_get("not_after")?)?,
        replaced_at: opt_time(r, "replaced_at")?,
        crl_number: u64_from_db(r.try_get("crl_number")?)?,
        crl,
    })
}

fn key_row(r: &SqliteRow) -> Result<SealKey, StoreError> {
    Ok(SealKey {
        id: id(&r.try_get::<String, _>("id")?)?,
        authority: id(&r.try_get::<String, _>("authority_id")?)?,
        account: id(&r.try_get::<String, _>("account_id")?)?,
        serial: r.try_get("serial")?,
        certificate: r.try_get("certificate")?,
        private_key: json(&r.try_get::<String, _>("private_key")?)?,
        not_before: from_millis(r.try_get("not_before")?)?,
        not_after: from_millis(r.try_get("not_after")?)?,
        replaced_at: opt_time(r, "replaced_at")?,
        revoked_at: opt_time(r, "revoked_at")?,
    })
}

/// Clears `account.seal_key_id` where it names `key`.
async fn forget(tx: &mut SqliteTx, key: SealKeyId) -> Result<(), StoreError> {
    sqlx::query("UPDATE account SET seal_key_id = NULL WHERE seal_key_id = ?1")
        .bind(key.to_string())
        .execute(&mut *tx.tx)
        .await?;
    Ok(())
}

#[async_trait]
impl SealTx for SqliteTx {
    async fn seal_authority_current(&mut self) -> Result<Option<SealAuthority>, StoreError> {
        let sql =
            format!("SELECT {AUTHORITY_COLUMNS} FROM seal_authority WHERE replaced_at IS NULL");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .fetch_optional(&mut *self.tx)
            .await?
            .as_ref()
            .map(authority_row)
            .transpose()
    }

    async fn seal_authorities(&mut self) -> Result<Vec<SealAuthority>, StoreError> {
        let sql = format!("SELECT {AUTHORITY_COLUMNS} FROM seal_authority ORDER BY not_before, id");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .fetch_all(&mut *self.tx)
            .await?
            .iter()
            .map(authority_row)
            .collect()
    }

    async fn insert_seal_authority(&mut self, a: &SealAuthority) -> Result<bool, StoreError> {
        // The partial unique index makes a second one in use a conflict.
        let inserted = sqlx::query(
            "INSERT INTO seal_authority (id, certificate, private_key, not_before, not_after,
                                         crl_number)
             VALUES (?1, ?2, ?3, ?4, ?5, 0)
             ON CONFLICT DO NOTHING",
        )
        .bind(a.id.to_string())
        .bind(&a.certificate)
        .bind(to_json(&a.private_key))
        .bind(millis(a.not_before))
        .bind(millis(a.not_after))
        .execute(&mut *self.tx)
        .await?;
        Ok(inserted.rows_affected() == 1)
    }

    async fn lock_seal_authority(
        &mut self,
        id: SealAuthorityId,
    ) -> Result<Option<SealAuthority>, StoreError> {
        let sql = format!("SELECT {AUTHORITY_COLUMNS} FROM seal_authority WHERE id = ?1");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id.to_string())
            .fetch_optional(&mut *self.tx)
            .await?
            .as_ref()
            .map(authority_row)
            .transpose()
    }

    async fn replace_seal_authority(
        &mut self,
        id: SealAuthorityId,
        at: OffsetDateTime,
    ) -> Result<bool, StoreError> {
        let replaced = sqlx::query(
            "UPDATE seal_authority SET replaced_at = ?1 WHERE id = ?2 AND replaced_at IS NULL",
        )
        .bind(millis(at))
        .bind(id.to_string())
        .execute(&mut *self.tx)
        .await?;
        Ok(replaced.rows_affected() == 1)
    }

    async fn put_seal_crl(
        &mut self,
        id: SealAuthorityId,
        number: u64,
        crl: &SealCrl,
    ) -> Result<(), StoreError> {
        let put = sqlx::query(
            "UPDATE seal_authority
             SET crl_number = ?1, crl = ?2, crl_this_update = ?3, crl_next_update = ?4
             WHERE id = ?5 AND crl_number < ?1",
        )
        .bind(u64_to_db(number)?)
        .bind(&crl.der)
        .bind(millis(crl.this_update))
        .bind(millis(crl.next_update))
        .bind(id.to_string())
        .execute(&mut *self.tx)
        .await?;
        if put.rows_affected() == 1 {
            Ok(())
        } else {
            Err(StoreError::Conflict("seal_authority.crl_number".into()))
        }
    }

    async fn remove_seal_crl(&mut self, id: SealAuthorityId) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE seal_authority SET crl = NULL, crl_this_update = NULL, crl_next_update = NULL
             WHERE id = ?1",
        )
        .bind(id.to_string())
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    async fn seal_key_current(
        &mut self,
        account: AccountId,
    ) -> Result<Option<SealKey>, StoreError> {
        let sql = format!(
            "SELECT {KEY_COLUMNS} FROM seal_key
             WHERE id = (SELECT seal_key_id FROM account WHERE id = ?1)
             AND account_id = ?1 AND replaced_at IS NULL AND revoked_at IS NULL"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(account.to_string())
            .fetch_optional(&mut *self.tx)
            .await?
            .as_ref()
            .map(key_row)
            .transpose()
    }

    async fn seal_key(&mut self, id: SealKeyId) -> Result<Option<SealKey>, StoreError> {
        let sql = format!("SELECT {KEY_COLUMNS} FROM seal_key WHERE id = ?1");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id.to_string())
            .fetch_optional(&mut *self.tx)
            .await?
            .as_ref()
            .map(key_row)
            .transpose()
    }

    async fn seal_keys(&mut self, account: AccountId) -> Result<Vec<SealKey>, StoreError> {
        let sql = format!(
            "SELECT {KEY_COLUMNS} FROM seal_key WHERE account_id = ?1 ORDER BY not_before, id"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(account.to_string())
            .fetch_all(&mut *self.tx)
            .await?
            .iter()
            .map(key_row)
            .collect()
    }

    async fn lock_seal_key(&mut self, id: SealKeyId) -> Result<Option<SealKey>, StoreError> {
        // BEGIN IMMEDIATE already excludes writers.
        self.seal_key(id).await
    }

    async fn seal_keys_in_use(&mut self, id: SealAuthorityId) -> Result<Vec<SealKey>, StoreError> {
        let sql = format!(
            "SELECT {KEY_COLUMNS} FROM seal_key
             WHERE authority_id = ?1 AND replaced_at IS NULL
             ORDER BY not_before, id"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(id.to_string())
            .fetch_all(&mut *self.tx)
            .await?
            .iter()
            .map(key_row)
            .collect()
    }

    async fn insert_seal_key(&mut self, k: &SealKey) -> Result<bool, StoreError> {
        // Only the account's key in use may be a conflict; a repeated serial number is an
        // error.
        let inserted = sqlx::query(
            "INSERT INTO seal_key (id, authority_id, account_id, serial, certificate, private_key,
                                   not_before, not_after)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (account_id) WHERE replaced_at IS NULL DO NOTHING",
        )
        .bind(k.id.to_string())
        .bind(k.authority.to_string())
        .bind(k.account.to_string())
        .bind(&k.serial)
        .bind(&k.certificate)
        .bind(to_json(&k.private_key))
        .bind(millis(k.not_before))
        .bind(millis(k.not_after))
        .execute(&mut *self.tx)
        .await?;
        if inserted.rows_affected() == 0 {
            return Ok(false);
        }
        sqlx::query("UPDATE account SET seal_key_id = ?1 WHERE id = ?2")
            .bind(k.id.to_string())
            .bind(k.account.to_string())
            .execute(&mut *self.tx)
            .await?;
        Ok(true)
    }

    async fn replace_seal_key(
        &mut self,
        id: SealKeyId,
        at: OffsetDateTime,
    ) -> Result<bool, StoreError> {
        let replaced = sqlx::query(
            "UPDATE seal_key SET replaced_at = ?1 WHERE id = ?2 AND replaced_at IS NULL",
        )
        .bind(millis(at))
        .bind(id.to_string())
        .execute(&mut *self.tx)
        .await?;
        forget(self, id).await?;
        Ok(replaced.rows_affected() == 1)
    }

    async fn revoke_seal_key(
        &mut self,
        id: SealKeyId,
        at: OffsetDateTime,
    ) -> Result<bool, StoreError> {
        let revoked = sqlx::query(
            "UPDATE seal_key SET revoked_at = ?1, replaced_at = COALESCE(replaced_at, ?1)
             WHERE id = ?2 AND revoked_at IS NULL",
        )
        .bind(millis(at))
        .bind(id.to_string())
        .execute(&mut *self.tx)
        .await?;
        forget(self, id).await?;
        Ok(revoked.rows_affected() == 1)
    }

    async fn revoked_seal_certificates(
        &mut self,
        id: SealAuthorityId,
    ) -> Result<Vec<RevokedCertificate>, StoreError> {
        sqlx::query(
            "SELECT serial, revoked_at FROM seal_key
             WHERE authority_id = ?1 AND revoked_at IS NOT NULL
             ORDER BY revoked_at, serial",
        )
        .bind(id.to_string())
        .fetch_all(&mut *self.tx)
        .await?
        .iter()
        .map(|r| {
            Ok(RevokedCertificate {
                serial: r.try_get("serial")?,
                revoked_at: from_millis(r.try_get("revoked_at")?)?,
            })
        })
        .collect()
    }
}
