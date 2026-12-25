//! Pure domain types and crypto for signxline. This crate does no I/O.

pub mod audit;
pub mod completion;
pub mod connect;
pub mod crypto;
pub mod envelope;
pub mod ids;
pub mod layout;
pub mod oauth;
pub mod secret;
pub mod totp;

pub use crypto::{CryptoError, KeyRing, MasterKey, SealedSecret, SecretPurpose, WrappedKey};
pub use ids::{
    AccountId, BlobId, EnvelopeId, IntegrationKeyId, JobId, RecipientIdGuid, SealAuthorityId,
    SealKeyId, UserId,
};
pub use secret::Secret;
