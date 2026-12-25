//! The keys that seal finished files (Plan 1.6 spec §6.2, §9): the authorities, one key per
//! account, and each authority's revocation list.

use async_trait::async_trait;
use signxline_core::{AccountId, SealAuthorityId, SealKeyId, SealedSecret};
use time::OffsetDateTime;

use crate::StoreError;

/// An authority that issues seal certificates. One at a time is current; the others stay for
/// what they have issued.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealAuthority {
    pub id: SealAuthorityId,
    /// DER.
    pub certificate: Vec<u8>,
    pub private_key: SealedSecret,
    pub not_before: OffsetDateTime,
    pub not_after: OffsetDateTime,
    pub replaced_at: Option<OffsetDateTime>,
    /// The highest number a list of this authority ever had, 0 before the first.
    pub crl_number: u64,
    pub crl: Option<SealCrl>,
}

/// A revocation list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealCrl {
    pub der: Vec<u8>,
    pub this_update: OffsetDateTime,
    pub next_update: OffsetDateTime,
}

/// An account's key with its certificate. In use while `replaced_at` is `None`. A replaced key
/// is still good for the files it sealed, a revoked one, which counts as replaced too, isn't.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealKey {
    pub id: SealKeyId,
    pub authority: SealAuthorityId,
    pub account: AccountId,
    /// The certificate's serial number, big endian.
    pub serial: Vec<u8>,
    /// DER.
    pub certificate: Vec<u8>,
    pub private_key: SealedSecret,
    pub not_before: OffsetDateTime,
    pub not_after: OffsetDateTime,
    pub replaced_at: Option<OffsetDateTime>,
    pub revoked_at: Option<OffsetDateTime>,
}

/// An entry of a revocation list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevokedCertificate {
    pub serial: Vec<u8>,
    pub revoked_at: OffsetDateTime,
}

/// The seal-key part of a transaction ([`Tx`](crate::Tx)).
///
/// Whoever makes a list, or changes a key of an authority, calls
/// [`lock_seal_authority`](SealTx::lock_seal_authority) first and reads the rest after it.
/// Whoever needs two authorities locks the older one first.
#[async_trait]
pub trait SealTx: Send {
    /// The authority in use.
    async fn seal_authority_current(&mut self) -> Result<Option<SealAuthority>, StoreError>;
    /// All authorities, the oldest first.
    async fn seal_authorities(&mut self) -> Result<Vec<SealAuthority>, StoreError>;
    /// Inserts `authority` as the one in use, without a list, whatever the row says. False,
    /// and nothing changes, if there is one in use already.
    async fn insert_seal_authority(
        &mut self,
        authority: &SealAuthority,
    ) -> Result<bool, StoreError>;
    /// Locks the authority's row until the transaction ends, then reads it.
    async fn lock_seal_authority(
        &mut self,
        id: SealAuthorityId,
    ) -> Result<Option<SealAuthority>, StoreError>;
    /// Takes the authority out of use. False if it was already.
    async fn replace_seal_authority(
        &mut self,
        id: SealAuthorityId,
        at: OffsetDateTime,
    ) -> Result<bool, StoreError>;
    /// Stores the authority's list. `Conflict` unless `number` is above its `crl_number`.
    async fn put_seal_crl(
        &mut self,
        id: SealAuthorityId,
        number: u64,
        crl: &SealCrl,
    ) -> Result<(), StoreError>;
    /// Removes the authority's list. `crl_number` stays.
    async fn remove_seal_crl(&mut self, id: SealAuthorityId) -> Result<(), StoreError>;

    /// The key that `account.seal_key_id` names.
    async fn seal_key_current(&mut self, account: AccountId)
    -> Result<Option<SealKey>, StoreError>;
    async fn seal_key(&mut self, id: SealKeyId) -> Result<Option<SealKey>, StoreError>;
    /// All keys of the account, the oldest first.
    async fn seal_keys(&mut self, account: AccountId) -> Result<Vec<SealKey>, StoreError>;
    /// Hold the key against revocation through the final completion commit.
    async fn lock_seal_key(&mut self, id: SealKeyId) -> Result<Option<SealKey>, StoreError>;
    /// The authority's keys that are in use, one per account.
    async fn seal_keys_in_use(&mut self, id: SealAuthorityId) -> Result<Vec<SealKey>, StoreError>;
    /// Inserts `key` as its account's key in use and sets `account.seal_key_id`. False, and
    /// nothing changes, if the account has one in use already.
    async fn insert_seal_key(&mut self, key: &SealKey) -> Result<bool, StoreError>;
    /// Takes the key out of use, not revoked. False if it was already. Clears
    /// `account.seal_key_id` if that names it.
    async fn replace_seal_key(
        &mut self,
        id: SealKeyId,
        at: OffsetDateTime,
    ) -> Result<bool, StoreError>;
    /// Revokes the key and takes it out of use, also if it was replaced before. False, and
    /// the first time stays, if it was revoked already. Clears `account.seal_key_id` if that
    /// names it.
    async fn revoke_seal_key(
        &mut self,
        id: SealKeyId,
        at: OffsetDateTime,
    ) -> Result<bool, StoreError>;
    /// The authority's revoked certificates, by time.
    async fn revoked_seal_certificates(
        &mut self,
        id: SealAuthorityId,
    ) -> Result<Vec<RevokedCertificate>, StoreError>;
}
