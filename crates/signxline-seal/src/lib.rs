//! The seal of a finished PDF (Plan 1.6 spec §6): a PAdES signature, B-B or with a
//! timestamp B-T. This crate knows no PDF beyond offsets. Whoever calls it says where the
//! space for the signature is, and it checks the bytes there before it signs.

mod authority;
mod cms;
mod crl;
mod keys;
mod operator;
mod tsa;

use std::fmt;
use std::ops::Range;

use der::Decode;
use sha2::{Digest, Sha256};
use x509_cert::Certificate;

pub use crate::authority::MakeError;
pub use crate::cms::PrivateKey;
use crate::cms::Signature;
pub use crate::keys::{
    CRL_RENEWAL_FAILED, Keys, KeysError, Reset, Rotation, SealIdentity, WrongClock,
};
pub use crate::operator::OperatorError;
pub use crate::tsa::{Tsa, TsaError};

/// Where the signature goes, as offsets into the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Space {
    /// The value of `/Contents`, from its `<` up to and including its `>`. Between them are
    /// zeros only.
    pub contents: Range<usize>,
    /// The array of `/ByteRange`, from its `[` up to and including its `]`. It is filled in
    /// already and covers all of the file but `contents`.
    pub byte_range: Range<usize>,
}

/// Why a file wasn't sealed. Its bytes are as they were.
#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum SealError {
    /// The space isn't what [`Space`] says. Nothing was signed.
    #[error("the space for the signature is not usable")]
    BadSpace,
    #[error("the signature needs {needed} bytes, more than its space has")]
    TooSmall { needed: usize },
    #[error("no timestamp: {0}")]
    Timestamp(#[from] TsaError),
    #[error("the seal key can't be used, or doesn't match its certificate")]
    Key,
}

/// Only certificates and what is made of them are encoded here, so what can't be is one of
/// those.
impl From<der::Error> for SealError {
    fn from(_: der::Error) -> SealError {
        SealError::Key
    }
}

/// Signs files with one key. Its `Debug` output shows nothing of the key but its curve.
pub struct Sealer {
    key: PrivateKey,
    chain: Vec<Vec<u8>>,
    tsa: Option<Tsa>,
}

impl fmt::Debug for Sealer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sealer")
            .field("key", &self.key)
            .field("certificates", &self.chain.len())
            .field("tsa", &self.tsa)
            .finish()
    }
}

impl Sealer {
    /// `chain` holds certificates in DER: first the one of `key`, then those that go into
    /// each signature with it. With `tsa` every seal gets a timestamp, or fails.
    pub fn new(
        key: PrivateKey,
        chain: Vec<Vec<u8>>,
        tsa: Option<Tsa>,
    ) -> Result<Sealer, SealError> {
        let leaf = chain.first().ok_or(SealError::Key)?;
        let leaf = Certificate::from_der(leaf).map_err(|_| SealError::Key)?;
        for certificate in &chain[1..] {
            Certificate::from_der(certificate).map_err(|_| SealError::Key)?;
        }
        if !key.matches(&leaf) {
            return Err(SealError::Key);
        }
        Ok(Sealer { key, chain, tsa })
    }

    /// Signs `pdf` and writes the signature into `space`. After an error `pdf` is unchanged.
    pub async fn seal(&self, pdf: &mut [u8], space: &Space) -> Result<(), SealError> {
        check(pdf, space)?;
        let mut hash = Sha256::new();
        for part in [&pdf[..space.contents.start], &pdf[space.contents.end..]] {
            for piece in part.chunks(HASH_PIECE) {
                hash.update(piece);
                tokio::task::yield_now().await;
            }
        }
        let signature = Signature::new(&hash.finalize(), &self.key, &self.chain)?;
        let token = match &self.tsa {
            Some(tsa) => Some(tsa.stamp(signature.value()).await?),
            None => None,
        };
        let signature = signature.finish(token)?;
        let hex = &mut pdf[space.contents.start + 1..space.contents.end - 1];
        if 2 * signature.len() > hex.len() {
            return Err(SealError::TooSmall {
                needed: signature.len(),
            });
        }
        for (byte, digits) in signature.iter().zip(hex.as_chunks_mut().0) {
            *digits = [HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]];
        }
        Ok(())
    }
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// How many bytes are hashed before other tasks get their turn.
const HASH_PIECE: usize = 4 << 20;

/// Checks that `space` is as [`Space`] says.
fn check(pdf: &[u8], space: &Space) -> Result<(), SealError> {
    let (contents, byte_range) = (&space.contents, &space.byte_range);
    let apart = contents.end <= byte_range.start || byte_range.end <= contents.start;
    let hex = pdf
        .get(contents.clone())
        .and_then(|b| b.strip_prefix(b"<")?.strip_suffix(b">"));
    let array = pdf
        .get(byte_range.clone())
        .and_then(|b| b.strip_prefix(b"[")?.strip_suffix(b"]"));
    let (Some(hex), Some(array), true) = (hex, array, apart) else {
        return Err(SealError::BadSpace);
    };
    let empty = !hex.is_empty() && hex.len() % 2 == 0 && hex.iter().all(|b| *b == b'0');
    let covered = [0, contents.start, contents.end, pdf.len() - contents.end];
    if empty && numbers(array).is_some_and(|n| n == covered) {
        Ok(())
    } else {
        Err(SealError::BadSpace)
    }
}

/// The numbers in an array of plain unsigned integers. Anything else gives `None`.
fn numbers(array: &[u8]) -> Option<[usize; 4]> {
    let mut parts = std::str::from_utf8(array)
        .ok()?
        .split_ascii_whitespace()
        .map(|n| {
            let digits = n.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| n.parse().ok()).flatten()
        });
    let four = [
        parts.next()??,
        parts.next()??,
        parts.next()??,
        parts.next()??,
    ];
    parts.next().is_none().then_some(four)
}

#[test]
fn exactly_four_numbers() {
    assert!(numbers(b"0 10 20 30 40").is_none());
    assert!(numbers(b"0 10 20").is_none());
}
